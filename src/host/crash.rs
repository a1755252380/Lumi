//! 进程级 Panic 与未捕获异常诊断日志，落盘至 `<data_dir>/diagnostics/crash.log`。
//! Release 版本采用 `windows_subsystem = "windows"` 与 `panic = "abort"`，
//! 正常情况下不会弹出控制台输出，此模块用于在闪退前尽量保留现场线索。

use std::{
    backtrace::Backtrace,
    ffi::c_void,
    fs::{self, OpenOptions},
    io::Write,
    path::PathBuf,
    sync::OnceLock,
    time::{SystemTime, UNIX_EPOCH},
};

use lumi_core::config::AppConfig;

const MAX_LOG_BYTES: u64 = 1024 * 1024;
const EXCEPTION_CONTINUE_SEARCH: i32 = 0;

static CRASH_LOG_PATH: OnceLock<PathBuf> = OnceLock::new();

#[repr(C)]
struct ExceptionRecord {
    exception_code: u32,
    exception_flags: u32,
    exception_record: *const ExceptionRecord,
    exception_address: *const c_void,
    number_parameters: u32,
    exception_information: [usize; 15],
}

#[repr(C)]
struct ExceptionPointers {
    exception_record: *const ExceptionRecord,
    context_record: *const c_void,
}

type UnhandledExceptionFilter =
    Option<unsafe extern "system" fn(*const ExceptionPointers) -> i32>;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetUnhandledExceptionFilter(filter: UnhandledExceptionFilter) -> UnhandledExceptionFilter;
    fn GetCurrentThreadId() -> u32;
}

/// 安装全局 panic hook 与 Win32 未捕获异常过滤器。
/// 必须在主逻辑启动前调用，且只记录诊断日志，不吞掉系统默认崩溃处理。
pub fn install() {
    let path = AppConfig::data_dir().join("diagnostics").join("crash.log");
    let _ = CRASH_LOG_PATH.set(path);

    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = info
            .payload()
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| info.payload().downcast_ref::<String>().map(String::as_str))
            .unwrap_or("<non-string panic payload>");
        let location = info
            .location()
            .map(|loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()))
            .unwrap_or_else(|| "<unknown>".into());
        let current = std::thread::current();
        let thread_name = current.name().unwrap_or("unnamed");
        let backtrace = Backtrace::force_capture();
        let entry = format!(
            "[PANIC] ts={} pid={} thread={} location={}\nmessage: {}\nbacktrace:\n{}\n",
            unix_secs(),
            std::process::id(),
            thread_name,
            location,
            payload,
            backtrace,
        );
        append_log(&entry);
        previous(info);
    }));

    // SAFETY: 仅注册静态函数指针作为进程级异常回调，返回 EXCEPTION_CONTINUE_SEARCH 保留 WER。
    unsafe {
        SetUnhandledExceptionFilter(Some(unhandled_exception_filter));
    }
}

unsafe extern "system" fn unhandled_exception_filter(info: *const ExceptionPointers) -> i32 {
    let (code, addr, flags) = if !info.is_null() {
        // SAFETY: 系统保证在未捕获异常回调期间指针有效。
        let record = unsafe { (*info).exception_record };
        if !record.is_null() {
            let rec = unsafe { &*record };
            (rec.exception_code, rec.exception_address as usize, rec.exception_flags)
        } else {
            (0, 0, 0)
        }
    } else {
        (0, 0, 0)
    };
    let tid = unsafe { GetCurrentThreadId() };
    let entry = format!(
        "[EXCEPTION] ts={} pid={} tid={} code=0x{code:08x} flags=0x{flags:08x} addr=0x{addr:016x}\n",
        unix_secs(),
        std::process::id(),
        tid,
    );
    append_log(&entry);
    EXCEPTION_CONTINUE_SEARCH
}

fn unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn append_log(entry: &str) {
    let Some(path) = CRASH_LOG_PATH.get() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let truncate = fs::metadata(path)
        .map(|meta| meta.len() >= MAX_LOG_BYTES)
        .unwrap_or(false);
    let mut options = OpenOptions::new();
    options.create(true).write(true);
    if truncate {
        options.truncate(true);
    } else {
        options.append(true);
    }
    if let Ok(mut file) = options.open(path) {
        let _ = file.write_all(entry.as_bytes());
        let _ = file.flush();
    }
}
