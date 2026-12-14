//! 禁网程序请求监控模块
//!
//! 原理：
//! - 通过按需 UAC 提权拉起 `--monitor-helper` 子进程，开启 Windows WFP 连接失败审计
//!   （子类别 GUID `{0CCE9226-69AE-11D9-BED3-505054503030}`）与 DNS 客户端日志。
//! - 轮询 Security 日志中的 Event ID 5157（防火墙拦截事件）以及 DNS-Client/Operational
//!   中的 Event ID 3008（DNS 解析结果），将拦截目标 IP 与最近解析的域名关联。
//! - 将原始事件以 JSONL 追加写入临时文件，由普通权限主进程实时读取、按“静界已禁网程序”
//!   过滤并持久化到 `blocked_requests.json`。
//! - 停止监控或主进程退出时，提权助手自动退出并按初始状态还原审计策略。

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Windows 审计子类别：筛选平台连接（Filtering Platform Connection），使用 GUID 兼容所有系统语言
const WFP_CONNECTION_SUBCATEGORY_GUID: &str = "{0CCE9226-69AE-11D9-BED3-505054503030}";
const DNS_LOG_CHANNEL: &str = "Microsoft-Windows-DNS-Client/Operational";
const BLOCKED_LOGS_FILE: &str = "blocked_requests.json";
const MAX_STORED_RECORDS: usize = 500;
const AGGREGATE_WINDOW_SECS: u64 = 300;
const DNS_CACHE_TTL_SECS: u64 = 900;

/// 提权助手写入 IPC 通道的单条原始拦截事件
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RawBlockedEvent {
    pub record_id: u64,
    pub timestamp: u64,
    pub exe_path: String,
    pub pid: u32,
    pub dest_ip: String,
    pub dest_port: u16,
    pub domain: String,
    pub protocol: String,
    pub direction: String,
}

/// 持久化到插件数据目录的聚合拦截记录
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlockedRequestRecord {
    pub id: u64,
    pub app_id: String,
    pub app_name: String,
    pub exe_path: String,
    pub dest_ip: String,
    pub dest_port: u16,
    pub domain: String,
    pub protocol: String,
    pub direction: String,
    pub first_seen: u64,
    pub last_seen: u64,
    pub count: u32,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct BlockedLogStore {
    pub next_id: u64,
    pub records: Vec<BlockedRequestRecord>,
}

impl BlockedLogStore {
    /// 写入一条归属于托管程序的拦截事件；5 分钟内相同目标自动合并计数并置顶
    pub fn record_event(
        &mut self,
        app_id: &str,
        app_name: &str,
        canonical_exe_path: &str,
        evt: &RawBlockedEvent,
    ) -> BlockedRequestRecord {
        if let Some(pos) = self.records.iter().position(|r| {
            r.app_id == app_id
                && r.dest_ip == evt.dest_ip
                && r.dest_port == evt.dest_port
                && r.protocol == evt.protocol
                && r.direction == evt.direction
                && evt.timestamp.saturating_sub(r.last_seen) <= AGGREGATE_WINDOW_SECS
        }) {
            let mut rec = self.records.remove(pos);
            rec.count = rec.count.saturating_add(1);
            rec.last_seen = rec.last_seen.max(evt.timestamp);
            if !evt.domain.is_empty() {
                rec.domain = evt.domain.clone();
            }
            self.records.insert(0, rec.clone());
            return rec;
        }

        self.next_id = self.next_id.saturating_add(1);
        let rec = BlockedRequestRecord {
            id: self.next_id,
            app_id: app_id.to_string(),
            app_name: app_name.to_string(),
            exe_path: canonical_exe_path.to_string(),
            dest_ip: evt.dest_ip.clone(),
            dest_port: evt.dest_port,
            domain: evt.domain.clone(),
            protocol: evt.protocol.clone(),
            direction: evt.direction.clone(),
            first_seen: evt.timestamp,
            last_seen: evt.timestamp,
            count: 1,
        };
        self.records.insert(0, rec.clone());
        if self.records.len() > MAX_STORED_RECORDS {
            self.records.truncate(MAX_STORED_RECORDS);
        }
        rec
    }

    /// 统计某个受控程序的累计拦截次数
    pub fn count_for_app(&self, app_id: &str) -> u32 {
        self.records
            .iter()
            .filter(|r| r.app_id == app_id)
            .map(|r| r.count)
            .fold(0u32, |acc, c| acc.saturating_add(c))
    }

    /// 全部累计拦截次数
    pub fn total_count(&self) -> u32 {
        self.records
            .iter()
            .map(|r| r.count)
            .fold(0u32, |acc, c| acc.saturating_add(c))
    }

    pub fn clear(&mut self) {
        self.records.clear();
    }

    pub fn clear_for_app(&mut self, app_id: &str) {
        self.records.retain(|r| r.app_id != app_id);
    }
}

pub fn load_logs(data_dir: Option<&PathBuf>) -> BlockedLogStore {
    let Some(path) = logs_path(data_dir) else {
        return BlockedLogStore::default();
    };
    let Ok(raw) = fs::read_to_string(path) else {
        return BlockedLogStore::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_logs(data_dir: Option<&PathBuf>, store: &BlockedLogStore) -> io::Result<()> {
    let Some(path) = logs_path(data_dir) else {
        return Ok(());
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    let data = serde_json::to_string_pretty(store)
        .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
    fs::write(&tmp, data)?;
    fs::rename(tmp, path)?;
    Ok(())
}

fn logs_path(data_dir: Option<&PathBuf>) -> Option<PathBuf> {
    data_dir.map(|d| d.join(BLOCKED_LOGS_FILE))
}

/// 归一化可执行文件路径，用于跨 NT/DOS 路径大小写无关比对
pub fn normalize_exe_path(path: &str) -> String {
    let trimmed = path.trim().trim_matches('"');
    let without_verbatim = trimmed
        .strip_prefix(r"\\?\")
        .unwrap_or(trimmed);
    without_verbatim.replace('/', "\\").to_lowercase()
}

/// 将 Unix 秒级时间戳格式化为本地时间 `MM-DD HH:MM:SS`
pub fn format_local_time(epoch_secs: u64) -> String {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
        use windows_sys::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
        use windows_sys::Win32::System::Time::FileTimeToSystemTime;

        // FILETIME 基准为 1601-01-01，与 1970-01-01 相差 11644473600 秒
        let ticks = epoch_secs.saturating_add(11_644_473_600).saturating_mul(10_000_000);
        let utc_ft = FILETIME {
            dwLowDateTime: (ticks & 0xFFFF_FFFF) as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        let mut local_ft = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut st: SYSTEMTIME = unsafe { std::mem::zeroed() };
        let ok = unsafe {
            FileTimeToLocalFileTime(&utc_ft, &mut local_ft) != 0
                && FileTimeToSystemTime(&local_ft, &mut st) != 0
        };
        if ok {
            return format!(
                "{:02}-{:02} {:02}:{:02}:{:02}",
                st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
            );
        }
    }
    format!("{epoch_secs}")
}

#[derive(Debug, Serialize, Deserialize)]
struct HelperStatus {
    ok: bool,
    message: String,
}

/// 主进程侧的提权监控控制器
pub struct MonitorController {
    active: bool,
    stop_flag_path: Option<PathBuf>,
    events_path: Option<PathBuf>,
    status_path: Option<PathBuf>,
    read_offset: u64,
    partial_line: String,
    #[cfg(windows)]
    helper_process: Option<windows_sys::Win32::Foundation::HANDLE>,
}

// HANDLE 仅在 Mutex 保护下跨线程传递与关闭，满足 Send
#[cfg(windows)]
unsafe impl Send for MonitorController {}

impl Default for MonitorController {
    fn default() -> Self {
        Self {
            active: false,
            stop_flag_path: None,
            events_path: None,
            status_path: None,
            read_offset: 0,
            partial_line: String::new(),
            #[cfg(windows)]
            helper_process: None,
        }
    }
}

impl MonitorController {
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// 按需 UAC 提权启动后台监控助手，等待其完成审计策略初始化后返回
    #[cfg(windows)]
    pub fn start(&mut self) -> Result<String, String> {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

        if self.active {
            return Ok("请求监控已在运行".to_string());
        }

        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let pid = std::process::id();
        let temp_dir = std::env::temp_dir();
        let stop_path = temp_dir.join(format!("lumi-netguard-mon-stop-{stamp}.flag"));
        let events_path = temp_dir.join(format!("lumi-netguard-mon-events-{stamp}.jsonl"));
        let status_path = temp_dir.join(format!("lumi-netguard-mon-status-{stamp}.json"));

        // 预创建事件文件，确保普通权限主进程拥有读写权限
        File::create(&events_path).map_err(|e| format!("创建监控事件临时文件失败: {e}"))?;

        let exe = std::env::current_exe().map_err(|e| format!("获取当前程序路径失败: {e}"))?;
        let params = format!(
            "--monitor-helper {} \"{}\" \"{}\" \"{}\"",
            pid,
            stop_path.display(),
            events_path.display(),
            status_path.display()
        );

        let to_wide = |s: &OsStr| -> Vec<u16> { s.encode_wide().chain(Some(0)).collect() };
        let verb_w = to_wide(OsStr::new("runas"));
        let file_w = to_wide(exe.as_os_str());
        let params_w = to_wide(OsStr::new(&params));

        let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS;
        info.lpVerb = verb_w.as_ptr();
        info.lpFile = file_w.as_ptr();
        info.lpParameters = params_w.as_ptr();
        info.nShow = SW_HIDE;

        let ok = unsafe { ShellExecuteExW(&mut info) };
        if ok == 0 {
            let _ = fs::remove_file(&events_path);
            let err = io::Error::last_os_error();
            return Err(format!("UAC 提权已取消或失败: {err}"));
        }

        let handle = if info.hProcess.is_null() {
            None
        } else {
            Some(info.hProcess)
        };

        // 最多等待 10 秒让提权助手完成审计策略启用并写入状态文件
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut init_status: Option<HelperStatus> = None;
        while Instant::now() < deadline {
            if let Ok(raw) = fs::read_to_string(&status_path) {
                if let Ok(parsed) = serde_json::from_str::<HelperStatus>(&raw) {
                    init_status = Some(parsed);
                    break;
                }
            }
            if let Some(h) = handle {
                if !is_handle_alive(h) {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(120));
        }

        let _ = fs::remove_file(&status_path);

        match init_status {
            Some(st) if st.ok => {
                self.active = true;
                self.stop_flag_path = Some(stop_path);
                self.events_path = Some(events_path);
                self.status_path = Some(status_path);
                self.read_offset = 0;
                self.partial_line.clear();
                self.helper_process = handle;
                Ok(st.message)
            }
            Some(st) => {
                let _ = fs::write(&stop_path, b"stop");
                let _ = fs::remove_file(&events_path);
                if let Some(h) = handle {
                    unsafe { CloseHandle(h) };
                }
                Err(st.message)
            }
            None => {
                let _ = fs::write(&stop_path, b"stop");
                let _ = fs::remove_file(&events_path);
                if let Some(h) = handle {
                    unsafe { CloseHandle(h) };
                }
                Err("监控助手启动超时或异常退出".to_string())
            }
        }
    }

    #[cfg(not(windows))]
    pub fn start(&mut self) -> Result<String, String> {
        Err("请求监控仅支持在 Windows 平台运行".to_string())
    }

    /// 停止监控助手并清理临时文件
    pub fn stop(&mut self) {
        if let Some(stop_path) = self.stop_flag_path.take() {
            let _ = fs::write(&stop_path, b"stop");
        }
        #[cfg(windows)]
        if let Some(h) = self.helper_process.take() {
            use windows_sys::Win32::Foundation::CloseHandle;
            use windows_sys::Win32::System::Threading::WaitForSingleObject;
            unsafe {
                // 最多等 1.5 秒让助手还原审计策略后退出
                WaitForSingleObject(h, 1500);
                CloseHandle(h);
            }
        }
        if let Some(p) = self.events_path.take() {
            let _ = fs::remove_file(p);
        }
        if let Some(p) = self.status_path.take() {
            let _ = fs::remove_file(p);
        }
        self.read_offset = 0;
        self.partial_line.clear();
        self.active = false;
    }

    /// 增量读取新到达的拦截事件；若助手异常退出则返回 `Ok((events, true))`
    pub fn poll_new_events(&mut self) -> (Vec<RawBlockedEvent>, bool) {
        if !self.active {
            return (Vec::new(), false);
        }

        let mut events = Vec::new();
        if let Some(path) = self.events_path.as_ref() {
            if let Ok(mut file) = File::open(path) {
                if let Ok(meta) = file.metadata() {
                    if meta.len() > self.read_offset
                        && file.seek(SeekFrom::Start(self.read_offset)).is_ok()
                    {
                        let mut buf = String::new();
                        if let Ok(n) = file.read_to_string(&mut buf) {
                            self.read_offset += n as u64;
                            self.partial_line.push_str(&buf);
                            while let Some(idx) = self.partial_line.find('\n') {
                                let line = self.partial_line[..idx].trim().to_string();
                                self.partial_line.drain(..=idx);
                                if !line.is_empty() {
                                    if let Ok(evt) = serde_json::from_str::<RawBlockedEvent>(&line) {
                                        events.push(evt);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        #[cfg(windows)]
        let died = self.helper_process.is_some_and(|h| !is_handle_alive(h));
        #[cfg(not(windows))]
        let died = false;

        if died {
            self.stop();
            return (events, true);
        }

        (events, false)
    }
}

impl Drop for MonitorController {
    fn drop(&mut self) {
        self.stop();
    }
}

/// 当进程以 `--monitor-helper <parent_pid> <stop_flag> <events_jsonl> <status_json>` 启动时执行
pub fn maybe_run_monitor_helper() -> Option<i32> {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(|s| s.as_str()) != Some("--monitor-helper") {
        return None;
    }

    let parent_pid: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(0);
    let stop_path = PathBuf::from(args.get(3).cloned().unwrap_or_default());
    let events_path = PathBuf::from(args.get(4).cloned().unwrap_or_default());
    let status_path = PathBuf::from(args.get(5).cloned().unwrap_or_default());

    #[cfg(windows)]
    {
        let code = run_windows_monitor_helper(parent_pid, &stop_path, &events_path, &status_path);
        Some(code)
    }
    #[cfg(not(windows))]
    {
        let _ = (parent_pid, stop_path, events_path, status_path);
        Some(1)
    }
}

#[cfg(windows)]
fn run_windows_monitor_helper(
    parent_pid: u32,
    stop_path: &Path,
    events_path: &Path,
    status_path: &Path,
) -> i32 {
    // 1. 检查并按需开启 WFP 连接失败审计（记录原始状态以便退出时还原）
    let prev_wfp_failure = query_wfp_failure_audit_enabled();
    if !prev_wfp_failure {
        if let Err(err) = set_wfp_failure_audit(true) {
            write_helper_status(status_path, false, &format!("开启防火墙拦截审计失败: {err}"));
            return 1;
        }
    }

    // 2. 尝试开启 DNS 客户端操作日志以关联域名（失败不阻塞主监控）
    let prev_dns_enabled = query_dns_log_enabled();
    let enabled_dns_ourselves = if !prev_dns_enabled {
        set_dns_log_enabled(true).is_ok()
    } else {
        false
    };

    // 3. 记录启动水位（只抓取开启监控之后的新事件，避免刷屏历史日志）
    let mut last_sec_id = query_latest_record_id("Security", "*[System[(EventID=5157)]]").unwrap_or(0);
    let mut last_dns_id =
        query_latest_record_id(DNS_LOG_CHANNEL, "*[System[(EventID=3008)]]").unwrap_or(0);

    // 验证 Security 日志可读
    if query_events_xml(
        "Security",
        &format!("*[System[(EventID=5157) and (EventRecordID > {last_sec_id})]]"),
        1,
    )
    .is_err()
    {
        if !prev_wfp_failure {
            let _ = set_wfp_failure_audit(false);
        }
        if enabled_dns_ourselves {
            let _ = set_dns_log_enabled(false);
        }
        write_helper_status(
            status_path,
            false,
            "无法读取 Windows Security 事件日志（请确认已授予管理员权限）",
        );
        return 1;
    }

    write_helper_status(status_path, true, "请求监控已启动");

    let dos_map = build_dos_device_map();
    let mut dns_cache: HashMap<String, (String, u64)> = HashMap::new();
    let mut last_prune = Instant::now();

    loop {
        if stop_path.exists() || (parent_pid != 0 && !is_pid_alive(parent_pid)) {
            break;
        }

        let now = now_epoch_secs();

        // 先拉取 DNS 3008 事件，建立 IP -> 域名 映射
        if let Ok(dns_xmls) = query_events_xml(
            DNS_LOG_CHANNEL,
            &format!("*[System[(EventID=3008) and (EventRecordID > {last_dns_id})]]"),
            64,
        ) {
            for xml in dns_xmls {
                if let Some((rec_id, domain, ips)) = parse_dns_3008_xml(&xml) {
                    if rec_id > last_dns_id {
                        last_dns_id = rec_id;
                    }
                    for ip in ips {
                        dns_cache.insert(ip, (domain.clone(), now));
                    }
                }
            }
        }

        // 再拉取 Security 5157 拦截事件
        if let Ok(sec_xmls) = query_events_xml(
            "Security",
            &format!("*[System[(EventID=5157) and (EventRecordID > {last_sec_id})]]"),
            64,
        ) {
            let mut batch: Vec<RawBlockedEvent> = Vec::new();
            for xml in sec_xmls {
                if let Some(mut evt) = parse_wfp_5157_xml(&xml, &dos_map, now) {
                    if evt.record_id > last_sec_id {
                        last_sec_id = evt.record_id;
                    }
                    let lookup_ip = strip_ipv4_mapped_prefix(&evt.dest_ip);
                    if let Some((domain, ts)) = dns_cache.get(lookup_ip) {
                        if now.saturating_sub(*ts) <= DNS_CACHE_TTL_SECS {
                            evt.domain = domain.clone();
                        }
                    }
                    batch.push(evt);
                }
            }

            if !batch.is_empty() {
                if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(events_path)
                {
                    for evt in batch {
                        if let Ok(line) = serde_json::to_string(&evt) {
                            let _ = writeln!(file, "{line}");
                        }
                    }
                }
            }
        }

        if last_prune.elapsed() >= Duration::from_secs(120) {
            last_prune = Instant::now();
            dns_cache.retain(|_, (_, ts)| now.saturating_sub(*ts) <= DNS_CACHE_TTL_SECS);
        }

        std::thread::sleep(Duration::from_millis(800));
    }

    // 退出前按初始状态还原系统审计配置
    if !prev_wfp_failure {
        let _ = set_wfp_failure_audit(false);
    }
    if enabled_dns_ourselves {
        let _ = set_dns_log_enabled(false);
    }
    let _ = fs::remove_file(stop_path);
    0
}

#[cfg(windows)]
fn write_helper_status(path: &Path, ok: bool, message: &str) {
    let st = HelperStatus {
        ok,
        message: message.to_string(),
    };
    if let Ok(json) = serde_json::to_string(&st) {
        let _ = fs::write(path, json);
    }
}

#[cfg(windows)]
fn is_handle_alive(handle: windows_sys::Win32::Foundation::HANDLE) -> bool {
    use windows_sys::Win32::Foundation::STILL_ACTIVE;
    use windows_sys::Win32::System::Threading::GetExitCodeProcess;

    let mut code: u32 = 0;
    let ok = unsafe { GetExitCodeProcess(handle, &mut code) };
    ok != 0 && code == STILL_ACTIVE as u32
}

#[cfg(windows)]
fn is_pid_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if h.is_null() {
        return false;
    }
    let alive = is_handle_alive(h);
    unsafe { CloseHandle(h) };
    alive
}

#[cfg(windows)]
fn query_wfp_failure_audit_enabled() -> bool {
    let mut cmd = Command::new("auditpol.exe");
    cmd.args([
        "/get",
        &format!("/subcategory:{WFP_CONNECTION_SUBCATEGORY_GUID}"),
        "/r",
    ]);
    cmd.creation_flags(CREATE_NO_WINDOW);
    let Ok(out) = cmd.output() else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    // CSV 第二行最后一列包含 Inclusion Setting（英文含 Failure，中文含 失败）
    text.lines().skip(1).any(|line| {
        let lower = line.to_lowercase();
        lower.contains("failure") || line.contains("失败")
    })
}

#[cfg(windows)]
fn set_wfp_failure_audit(enable: bool) -> Result<(), String> {
    let flag = if enable {
        "/failure:enable"
    } else {
        "/failure:disable"
    };
    let mut cmd = Command::new("auditpol.exe");
    cmd.args([
        "/set",
        &format!("/subcategory:{WFP_CONNECTION_SUBCATEGORY_GUID}"),
        flag,
    ]);
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = cmd
        .output()
        .map_err(|e| format!("执行 auditpol 失败: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        Err(if !stderr.is_empty() { stderr } else { stdout })
    }
}

#[cfg(windows)]
fn query_dns_log_enabled() -> bool {
    let mut cmd = Command::new("wevtutil.exe");
    cmd.args(["gl", DNS_LOG_CHANNEL]);
    cmd.creation_flags(CREATE_NO_WINDOW);
    let Ok(out) = cmd.output() else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    let text = String::from_utf8_lossy(&out.stdout).to_lowercase();
    text.lines()
        .any(|l| l.trim().starts_with("enabled:") && l.contains("true"))
}

#[cfg(windows)]
fn set_dns_log_enabled(enable: bool) -> Result<(), String> {
    let mut cmd = Command::new("wevtutil.exe");
    cmd.args([
        "sl",
        DNS_LOG_CHANNEL,
        if enable { "/e:true" } else { "/e:false" },
    ]);
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = cmd
        .output()
        .map_err(|e| format!("执行 wevtutil 失败: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// 枚举 A:..Z: 盘符，构造 NT 设备路径（如 `\device\harddiskvolume3`）到盘符（`c:`）的映射表
#[cfg(windows)]
fn build_dos_device_map() -> HashMap<String, String> {
    use windows_sys::Win32::Storage::FileSystem::QueryDosDeviceW;

    let mut map = HashMap::new();
    let mut buf = vec![0u16; 512];
    for letter in b'A'..=b'Z' {
        let drive_str = format!("{}:", letter as char);
        let drive_w: Vec<u16> = drive_str.encode_utf16().chain(Some(0)).collect();
        let len = unsafe { QueryDosDeviceW(drive_w.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) };
        if len > 0 {
            let first_end = buf[..len as usize]
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(len as usize);
            let nt_dev = String::from_utf16_lossy(&buf[..first_end]).to_lowercase();
            if !nt_dev.is_empty() {
                map.insert(nt_dev, drive_str.to_lowercase());
            }
        }
    }
    map
}

#[cfg(windows)]
fn query_latest_record_id(channel: &str, xpath: &str) -> Result<u64, String> {
    use windows_sys::Win32::System::EventLog::{
        EvtClose, EvtNext, EvtQuery, EvtQueryChannelPath, EvtQueryReverseDirection,
    };

    let ch_w: Vec<u16> = channel.encode_utf16().chain(Some(0)).collect();
    let q_w: Vec<u16> = xpath.encode_utf16().chain(Some(0)).collect();
    let query_handle = unsafe {
        EvtQuery(
            0,
            ch_w.as_ptr(),
            q_w.as_ptr(),
            EvtQueryChannelPath | EvtQueryReverseDirection,
        )
    };
    if query_handle == 0 {
        return Err("EvtQuery 失败".to_string());
    }

    let mut evt_handle: isize = 0;
    let mut returned: u32 = 0;
    let ok = unsafe { EvtNext(query_handle, 1, &mut evt_handle, 1000, 0, &mut returned) };
    let mut latest = 0u64;
    if ok != 0 && returned == 1 && evt_handle != 0 {
        if let Some(xml) = render_event_xml(evt_handle) {
            latest = extract_tag_text(&xml, "EventRecordID")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
        }
        unsafe { EvtClose(evt_handle) };
    }
    unsafe { EvtClose(query_handle) };
    Ok(latest)
}

#[cfg(windows)]
fn query_events_xml(channel: &str, xpath: &str, max_count: usize) -> Result<Vec<String>, String> {
    use windows_sys::Win32::System::EventLog::{
        EvtClose, EvtNext, EvtQuery, EvtQueryChannelPath, EvtQueryForwardDirection,
    };

    let ch_w: Vec<u16> = channel.encode_utf16().chain(Some(0)).collect();
    let q_w: Vec<u16> = xpath.encode_utf16().chain(Some(0)).collect();
    let query_handle = unsafe {
        EvtQuery(
            0,
            ch_w.as_ptr(),
            q_w.as_ptr(),
            EvtQueryChannelPath | EvtQueryForwardDirection,
        )
    };
    if query_handle == 0 {
        return Err("EvtQuery 失败".to_string());
    }

    let mut out = Vec::new();
    let mut handles = vec![0isize; max_count.clamp(1, 64)];
    let mut returned: u32 = 0;
    let ok = unsafe {
        EvtNext(
            query_handle,
            handles.len() as u32,
            handles.as_mut_ptr(),
            1000,
            0,
            &mut returned,
        )
    };
    if ok != 0 && returned > 0 {
        for &h in &handles[..returned as usize] {
            if h != 0 {
                if let Some(xml) = render_event_xml(h) {
                    out.push(xml);
                }
                unsafe { EvtClose(h) };
            }
        }
    }
    unsafe { EvtClose(query_handle) };
    Ok(out)
}

#[cfg(windows)]
fn render_event_xml(event_handle: isize) -> Option<String> {
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, GetLastError};
    use windows_sys::Win32::System::EventLog::{EvtRender, EvtRenderEventXml};

    let mut buf_used: u32 = 0;
    let mut prop_count: u32 = 0;
    let mut buf = vec![0u16; 2048];
    let ok = unsafe {
        EvtRender(
            0,
            event_handle,
            EvtRenderEventXml,
            (buf.len() * 2) as u32,
            buf.as_mut_ptr() as *mut c_void,
            &mut buf_used,
            &mut prop_count,
        )
    };
    if ok == 0 {
        let err = unsafe { GetLastError() };
        if err != ERROR_INSUFFICIENT_BUFFER || buf_used == 0 {
            return None;
        }
        buf.resize((buf_used as usize / 2) + 2, 0);
        let ok2 = unsafe {
            EvtRender(
                0,
                event_handle,
                EvtRenderEventXml,
                (buf.len() * 2) as u32,
                buf.as_mut_ptr() as *mut c_void,
                &mut buf_used,
                &mut prop_count,
            )
        };
        if ok2 == 0 {
            return None;
        }
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..end]))
}

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 将 NT 设备路径（如 `\device\harddiskvolume3\app\foo.exe`）转换为 DOS 路径（`c:\app\foo.exe`）
pub fn nt_path_to_dos_path(raw: &str, dos_map: &HashMap<String, String>) -> String {
    let lower = raw.trim().to_lowercase();
    for (nt_prefix, drive) in dos_map {
        if let Some(rest) = lower.strip_prefix(nt_prefix.as_str()) {
            if rest.is_empty() || rest.starts_with('\\') {
                return format!("{drive}{rest}");
            }
        }
    }
    lower
}

pub fn strip_ipv4_mapped_prefix(ip: &str) -> &str {
    ip.strip_prefix("::ffff:").unwrap_or(ip)
}

/// 解析 Windows Security Event ID 5157 的 XML
pub fn parse_wfp_5157_xml(
    xml: &str,
    dos_map: &HashMap<String, String>,
    fallback_ts: u64,
) -> Option<RawBlockedEvent> {
    let record_id = extract_tag_text(xml, "EventRecordID")?.parse::<u64>().ok()?;
    let app_raw = extract_event_data(xml, "Application")?;
    if app_raw.is_empty() || app_raw == "-" {
        return None;
    }
    let dest_ip = extract_event_data(xml, "DestAddress").unwrap_or_default();
    if dest_ip.is_empty() || dest_ip == "-" {
        return None;
    }
    let dest_port = extract_event_data(xml, "DestPort")
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    let pid = extract_event_data(xml, "ProcessID")
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    let proto_num = extract_event_data(xml, "Protocol")
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    let protocol = match proto_num {
        6 => "TCP".to_string(),
        17 => "UDP".to_string(),
        1 => "ICMP".to_string(),
        58 => "ICMPv6".to_string(),
        n => format!("PROTO({n})"),
    };
    let dir_raw = extract_event_data(xml, "Direction").unwrap_or_default();
    let direction = if dir_raw.contains("14592") {
        "入站".to_string()
    } else {
        "出站".to_string()
    };

    let exe_path = nt_path_to_dos_path(&app_raw, dos_map);

    Some(RawBlockedEvent {
        record_id,
        timestamp: fallback_ts,
        exe_path,
        pid,
        dest_ip: strip_ipv4_mapped_prefix(&dest_ip).to_string(),
        dest_port,
        domain: String::new(),
        protocol,
        direction,
    })
}

/// 解析 `Microsoft-Windows-DNS-Client/Operational` Event ID 3008 的 XML，提取 `(record_id, domain, ips)`
pub fn parse_dns_3008_xml(xml: &str) -> Option<(u64, String, Vec<String>)> {
    let record_id = extract_tag_text(xml, "EventRecordID")?.parse::<u64>().ok()?;
    let query_name = extract_event_data(xml, "QueryName")?
        .trim()
        .trim_end_matches('.')
        .to_string();
    if query_name.is_empty() {
        return None;
    }
    let results = extract_event_data(xml, "QueryResults").unwrap_or_default();
    let mut ips = Vec::new();
    for token in results.split(';') {
        let t = token.trim();
        if t.is_empty() || t.starts_with("type:") {
            continue;
        }
        let cleaned = strip_ipv4_mapped_prefix(t);
        if let Ok(addr) = cleaned.parse::<IpAddr>() {
            if !addr.is_loopback() && !addr.is_unspecified() {
                ips.push(addr.to_string());
            }
        }
    }
    if ips.is_empty() {
        return None;
    }
    Some((record_id, query_name, ips))
}

fn extract_tag_text(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)? + start;
    Some(xml_unescape(xml[start..end].trim()))
}

fn extract_event_data(xml: &str, name: &str) -> Option<String> {
    let single = format!("Name='{name}'>");
    let double = format!("Name=\"{name}\">");
    let start = if let Some(i) = xml.find(&single) {
        i + single.len()
    } else if let Some(i) = xml.find(&double) {
        i + double.len()
    } else {
        return None;
    };
    let end = xml[start..].find("</Data>")? + start;
    Some(xml_unescape(xml[start..end].trim()))
}

fn xml_unescape(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wfp_5157_xml_and_maps_nt_path() {
        let xml = r#"
        <Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'>
          <System>
            <EventID>5157</EventID>
            <EventRecordID>9981</EventRecordID>
          </System>
          <EventData>
            <Data Name='ProcessID'>4321</Data>
            <Data Name='Application'>\device\harddiskvolume3\tools\suspect.exe</Data>
            <Data Name='Direction'>%%14593</Data>
            <Data Name='DestAddress'>::ffff:142.250.190.46</Data>
            <Data Name='DestPort'>443</Data>
            <Data Name='Protocol'>6</Data>
          </EventData>
        </Event>
        "#;
        let mut dos_map = HashMap::new();
        dos_map.insert("\\device\\harddiskvolume3".to_string(), "c:".to_string());

        let evt = parse_wfp_5157_xml(xml, &dos_map, 1_700_000_000).unwrap();
        assert_eq!(evt.record_id, 9981);
        assert_eq!(evt.exe_path, r"c:\tools\suspect.exe");
        assert_eq!(evt.dest_ip, "142.250.190.46");
        assert_eq!(evt.dest_port, 443);
        assert_eq!(evt.protocol, "TCP");
        assert_eq!(evt.direction, "出站");
    }

    #[test]
    fn parses_dns_3008_xml_results() {
        let xml = r#"
        <Event>
          <System><EventRecordID>55</EventRecordID></System>
          <EventData>
            <Data Name="QueryName">telemetry.bad-app.example.</Data>
            <Data Name="QueryResults">type: 5 edge.example.net;::ffff:93.184.216.34;127.0.0.1;</Data>
          </EventData>
        </Event>
        "#;
        let (id, domain, ips) = parse_dns_3008_xml(xml).unwrap();
        assert_eq!(id, 55);
        assert_eq!(domain, "telemetry.bad-app.example");
        assert_eq!(ips, vec!["93.184.216.34".to_string()]);
    }

    #[test]
    fn log_store_aggregates_repeated_attempts_within_window() {
        let mut store = BlockedLogStore::default();
        let e1 = RawBlockedEvent {
            record_id: 1,
            timestamp: 1000,
            exe_path: r"c:\app\a.exe".into(),
            pid: 100,
            dest_ip: "1.2.3.4".into(),
            dest_port: 443,
            domain: String::new(),
            protocol: "TCP".into(),
            direction: "出站".into(),
        };
        let e2 = RawBlockedEvent {
            record_id: 2,
            timestamp: 1030,
            domain: "api.secret.test".into(),
            ..e1.clone()
        };
        store.record_event("app-1", "a.exe", r"C:\app\a.exe", &e1);
        let merged = store.record_event("app-1", "a.exe", r"C:\app\a.exe", &e2);

        assert_eq!(store.records.len(), 1);
        assert_eq!(merged.count, 2);
        assert_eq!(merged.domain, "api.secret.test");
        assert_eq!(store.count_for_app("app-1"), 2);
    }
}
