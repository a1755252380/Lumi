use std::{
    os::windows::{ffi::OsStrExt, io::OwnedHandle},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{FreeLibrary, HANDLE, HMODULE, HWND, INVALID_HANDLE_VALUE, LPARAM, WPARAM},
        System::{
            Com::CoCreateGuid,
            LibraryLoader::{
                GetModuleFileNameW, GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
            },
            Memory::{CreateFileMappingW, PAGE_READWRITE},
            Threading::{CreateEventW, GetCurrentProcessId, SetEvent},
        },
        UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId, PostMessageW, WM_APP},
    },
    core::{GUID, HRESULT, PCWSTR, Result, s, w},
};

use super::{TaskbarMode, TaskbarWindow};
use crate::{
    protocol::{self, Mode, Page},
    tap_ipc::{Mapping, owned},
};

pub(crate) const TAP_RESULT: u32 = WM_APP + 50;
const MAX_ATTEMPTS: u8 = 3;
static PROBE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Default)]
pub(crate) struct TapBridge {
    enabled: bool,
    pid: Option<u32>,
    attempts: u8,
    probe: Option<Probe>,
    session: Option<Session>,
    retiring: Option<Session>,
}

impl TapBridge {
    // 统计本轮仍未被 DLL 读取的请求。回执不能证明屏幕已完成绘制。
    pub fn diagnostics(&self) -> (bool, u8, Option<u32>, usize) {
        let pending = self.session.as_ref().map_or(0, Session::pending);
        (
            self.enabled,
            self.attempts,
            self.session.as_ref().map(Session::status),
            pending,
        )
    }

    // 读取回执只保证 DLL 收到请求，还需 XAML 线程确认本轮实际属性。
    pub(super) fn verified(&self, bars: &[(TaskbarWindow, TaskbarMode)], light: bool) -> bool {
        !self.enabled
            || self.session.as_ref().is_some_and(|session| {
                session.pending() == 0
                    && session.status() == protocol::VERIFIED
                    && bars.iter().all(|&(window, mode)| {
                        mode == TaskbarMode::Normal
                            || (window.pid() == session.pid
                                && session.mapping.page().slots.iter().any(|slot| {
                                    slot.window.load(Ordering::Acquire) == window.hwnd.0 as usize
                                        && Mode::decode(slot.reply.load(Ordering::Acquire))
                                            == Some(as_mode(mode, light))
                                }))
                    })
            })
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            self.reset();
        }
    }

    pub fn reset(&mut self) {
        self.probe = None;
        if let Some(session) = self.session.take() {
            session.stop();
            self.retiring = Some(session);
        }
        self.pid = None;
        self.attempts = 0;
    }

    /// 登录后期每次只补一次探测机会，不打断已连接的会话或正在进行的探测。
    pub(super) fn allow_late_probe(&mut self) {
        if self.enabled
            && self.attempts >= MAX_ATTEMPTS
            && self.probe.is_none()
            && self.session.is_none()
        {
            self.attempts = MAX_ATTEMPTS - 1;
        }
    }

    fn retry_pending(&self) -> bool {
        self.enabled
            && (1..MAX_ATTEMPTS).contains(&self.attempts)
            && self.probe.is_none()
            && self.session.is_none()
    }

    pub fn update(
        &mut self,
        host: HWND,
        windows: &[(TaskbarWindow, TaskbarMode)],
        light: bool,
        force: bool,
        retry: bool,
    ) -> bool {
        if !self.enabled {
            return false;
        }
        let current_pid = shell_pid();
        if self.pid != current_pid {
            self.reset();
        }
        let Some(pid) =
            current_pid.filter(|pid| windows.iter().any(|(window, _)| window.pid() == *pid))
        else {
            return false;
        };
        if let Some(probe) = &self.probe {
            match probe.result.try_recv() {
                Ok(session) => {
                    self.session = session;
                    self.probe = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.probe = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if self
            .session
            .as_ref()
            .is_some_and(|session| matches!(session.status(), protocol::FAILED | protocol::CLOSED))
        {
            self.session = None;
        }
        // 启动时若全部屏幕都要求原生外观，等首次需要材质时再探测。
        // 已建立的会话必须继续接收原生请求，才能撤销之前的 XAML 修改。
        if self.session.is_none()
            && self.probe.is_none()
            && !windows
                .iter()
                .any(|(window, context)| window.pid() == pid && *context != TaskbarMode::Normal)
        {
            return false;
        }
        if self.attempts == 0 || (retry && self.retry_pending()) {
            self.pid = Some(pid);
            self.attempts += 1;
            let retiring = self.retiring.take().filter(|session| session.pid == pid);
            self.probe = Probe::start(host, pid, retiring);
        }
        self.update_session(windows, light, force, retry)
    }

    fn update_session(
        &mut self,
        windows: &[(TaskbarWindow, TaskbarMode)],
        light: bool,
        force: bool,
        retry: bool,
    ) -> bool {
        if let Some(session) = &mut self.session {
            let changed = session.publish(windows, light, force);
            // 仅在发出请求之后复查。定时重试只补发通知，保持序号以识别迟到的回执。
            if changed {
                session.missed = 0;
                return true;
            }
            if session.pending() == 0 {
                session.missed = 0;
                return false;
            }
            if !retry {
                return true;
            }
            session.missed += 1;
            if session.missed < MAX_ATTEMPTS {
                session.notify();
                return true;
            }
            // 连续无回执时先关闭旧会话，沿用现有探测上限，避免反复重连。
            session.stop();
            self.retiring = self.session.take();
        }
        self.retry_pending()
    }
}

struct Probe {
    canceled: Arc<AtomicBool>,
    result: mpsc::Receiver<Option<Session>>,
}

impl Probe {
    fn start(host: HWND, pid: u32, retiring: Option<Session>) -> Option<Self> {
        let (send, result) = mpsc::channel();
        let canceled = Arc::new(AtomicBool::new(false));
        let cancellation = Arc::clone(&canceled);
        let host = host.0 as usize;
        thread::Builder::new()
            .name("lumi-xaml-init".into())
            .spawn(move || {
                let session = PROBE_LOCK.lock().ok().and_then(|_guard| {
                    if cancellation.load(Ordering::Acquire) {
                        return None;
                    }
                    if let Some(session) = retiring
                        && wait_for_status(&session, Duration::from_millis(500), |status| {
                            matches!(status, protocol::CLOSED | protocol::FAILED)
                        }) != protocol::CLOSED
                    {
                        return None;
                    }
                    // 文件系统探测也留在工作线程，避免阻塞宿主窗口消息循环。
                    let dll = std::env::current_exe()
                        .ok()?
                        .with_file_name("lumi_taskbar_tap.dll");
                    if !dll.is_file() {
                        return None;
                    }
                    let staged = stage_tap_dll(&dll).unwrap_or(dll);
                    let dll: Vec<u16> = staged.as_os_str().encode_wide().chain([0]).collect();
                    attach(pid, &dll, &cancellation)
                });
                let ready = usize::from(session.is_some());
                if !cancellation.load(Ordering::Acquire) && send.send(session).is_ok() {
                    let _ = unsafe {
                        PostMessageW(HWND(host as *mut _), TAP_RESULT, WPARAM(ready), LPARAM(0))
                    };
                }
            })
            .ok()?;
        Some(Self { canceled, result })
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        self.canceled.store(true, Ordering::Release);
    }
}

struct Session {
    pid: u32,
    _file: OwnedHandle,
    mapping: Mapping,
    change: OwnedHandle,
    stop: OwnedHandle,
    sequence: u32,
    missed: u8,
}

impl Session {
    fn new(pid: u32, token: &[u16]) -> Result<Self> {
        let names = Names::new(token).unwrap();
        let file = owned(unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                0,
                size_of::<Page>() as u32,
                PCWSTR(names.page.as_ptr()),
            )
        }?);
        let mapping = Mapping::map(&file)?;
        let change =
            owned(unsafe { CreateEventW(None, false, false, PCWSTR(names.change.as_ptr())) }?);
        let stop = owned(unsafe { CreateEventW(None, true, false, PCWSTR(names.stop.as_ptr())) }?);
        let page = mapping.page();
        page.owner
            .store(unsafe { GetCurrentProcessId() }, Ordering::Relaxed);
        page.target.store(pid, Ordering::Relaxed);
        page.magic.store(protocol::MAGIC, Ordering::Release);
        Ok(Self {
            pid,
            _file: file,
            mapping,
            change,
            stop,
            sequence: 0,
            missed: 0,
        })
    }

    fn status(&self) -> u32 {
        self.mapping.page().status.load(Ordering::Acquire)
    }

    fn stop(&self) {
        let _ = unsafe { SetEvent(crate::tap_ipc::raw(&self.stop)) };
    }

    fn pending(&self) -> usize {
        self.mapping
            .page()
            .slots
            .iter()
            .filter(|slot| {
                let request = slot.request.load(Ordering::Acquire);
                request != 0 && request != slot.reply.load(Ordering::Acquire)
            })
            .count()
    }

    fn notify(&self) {
        // SAFETY: 会话在通知期间持有事件句柄。
        let _ = unsafe { SetEvent(crate::tap_ipc::raw(&self.change)) };
    }

    fn publish(
        &mut self,
        windows: &[(TaskbarWindow, TaskbarMode)],
        light: bool,
        force: bool,
    ) -> bool {
        let page = self.mapping.page();
        let mut changed = false;
        for slot in &page.slots {
            let current = slot.window.load(Ordering::Relaxed);
            if current != 0
                && !windows.iter().any(|(window, _)| {
                    window.hwnd.0 as usize == current && window.pid() == self.pid
                })
            {
                slot.request.store(0, Ordering::Release);
                slot.window.store(0, Ordering::Release);
                changed = true;
            }
        }
        for &(window, context) in windows
            .iter()
            .filter(|(window, _)| window.pid() == self.pid)
        {
            let hwnd = window.hwnd.0 as usize;
            let Some(slot) = page
                .slots
                .iter()
                .find(|slot| slot.window.load(Ordering::Relaxed) == hwnd)
                .or_else(|| {
                    page.slots
                        .iter()
                        .find(|slot| slot.window.load(Ordering::Relaxed) == 0)
                })
            else {
                break;
            };
            let mode = as_mode(context, light);
            if !force && Mode::decode(slot.request.load(Ordering::Relaxed)) == Some(mode) {
                continue;
            }
            self.sequence = self.sequence.wrapping_add(1).max(1);
            slot.window.store(hwnd, Ordering::Relaxed);
            slot.request
                .store(mode.encode(self.sequence), Ordering::Release);
            changed = true;
        }
        if changed {
            self.notify();
        }
        changed
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Names {
    page: [u16; 54],
    change: [u16; 54],
    stop: [u16; 54],
}

impl Names {
    fn new(token: &[u16]) -> Option<Self> {
        Some(Self {
            page: protocol::object_name(token, b'M' as u16)?,
            change: protocol::object_name(token, b'C' as u16)?,
            stop: protocol::object_name(token, b'S' as u16)?,
        })
    }
}

fn as_mode(mode: TaskbarMode, light: bool) -> Mode {
    match mode {
        TaskbarMode::Normal => Mode::Normal,
        TaskbarMode::Clear | TaskbarMode::Mica | TaskbarMode::Solid | TaskbarMode::Gradient => {
            Mode::Clear
        }
        TaskbarMode::Blur => Mode::Blur,
        TaskbarMode::Acrylic if light => Mode::AcrylicLight,
        TaskbarMode::Acrylic => Mode::AcrylicDark,
    }
}

fn stage_tap_dll(source: &std::path::Path) -> Option<std::path::PathBuf> {
    let dir = lumi_core::config::AppConfig::data_dir()
        .join("cache")
        .join("tap");
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let dest = dir.join(format!("aether_tap_{}_{}.dll", std::process::id(), stamp));
    std::fs::copy(source, &dest).ok()?;
    Some(dest)
}

pub(super) fn shell_pid() -> Option<u32> {
    let mut pid = 0;
    let window = unsafe { GetShellWindow() };
    if window.is_invalid() {
        return None;
    }
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    (pid != 0).then_some(pid)
}

struct Module(HMODULE);

impl Drop for Module {
    fn drop(&mut self) {
        let _ = unsafe { FreeLibrary(self.0) };
    }
}

type Initialize = unsafe extern "system" fn(PCWSTR, u32, PCWSTR, PCWSTR, GUID, PCWSTR) -> HRESULT;
const ENDPOINT_NOT_FOUND: HRESULT = HRESULT(0x80070490_u32 as i32);

fn attach(pid: u32, dll: &[u16], canceled: &AtomicBool) -> Option<Session> {
    let Ok(library) = (unsafe {
        LoadLibraryExW(
            w!("Windows.UI.Xaml.dll"),
            HANDLE::default(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    }) else {
        return None;
    };
    let library = Module(library);
    let function = unsafe { GetProcAddress(library.0, s!("InitializeXamlDiagnosticsEx")) }?;
    let initialize = unsafe {
        std::mem::transmute::<unsafe extern "system" fn() -> isize, Initialize>(function)
    };
    let mut diagnostics = [0u16; 1024];
    let length = unsafe { GetModuleFileNameW(library.0, &mut diagnostics) } as usize;
    if length == 0 || length >= diagnostics.len() {
        return None;
    }
    let start = Instant::now();
    for index in 1..=16 {
        if canceled.load(Ordering::Acquire) || start.elapsed() >= Duration::from_secs(4) {
            return None;
        }
        // A rejected island never observes the winning island's command or stop events.
        let token: Vec<u16> = format!("{:032x}", unsafe { CoCreateGuid().ok()? }.to_u128())
            .encode_utf16()
            .chain([0])
            .collect();
        let session = Session::new(pid, &token[..32]).ok()?;
        let name: Vec<_> = format!("VisualDiagConnection{index}")
            .encode_utf16()
            .chain([0])
            .collect();
        let result = unsafe {
            initialize(
                PCWSTR(name.as_ptr()),
                pid,
                PCWSTR(diagnostics.as_ptr()),
                PCWSTR(dll.as_ptr()),
                GUID::from_u128(protocol::CLSID_U128),
                PCWSTR(token.as_ptr()),
            )
        };
        if result == ENDPOINT_NOT_FOUND {
            continue;
        }
        if result.0 != 0 {
            return None;
        }
        if wait_for_status(&session, Duration::from_millis(200), |status| {
            canceled.load(Ordering::Acquire)
                || matches!(
                    status,
                    protocol::READY | protocol::FAILED | protocol::CLOSED
                )
        }) == protocol::READY
            && !canceled.load(Ordering::Acquire)
        {
            return Some(session);
        }
        session.stop();
        let status = wait_for_status(&session, Duration::from_millis(200), |status| {
            !matches!(status, 0 | protocol::ATTACHED | protocol::READY)
        });
        // Wait for UI-thread unsubscription before probing the next island.
        // A zero status means no subscription was created.
        if !matches!(status, 0 | protocol::CLOSED) {
            return None;
        }
    }
    None
}

fn wait_for_status(session: &Session, timeout: Duration, done: impl Fn(u32) -> bool) -> u32 {
    let deadline = Instant::now() + timeout;
    loop {
        let status = session.status();
        let remaining = deadline.saturating_duration_since(Instant::now());
        if done(status) || remaining.is_zero() {
            return status;
        }
        thread::sleep(remaining.min(Duration::from_millis(20)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "使用桌面窗口标识和独立共享内存，不连接 Explorer"]
    fn live_isolated_session_retries_and_late_reply() {
        let mut bars = [(
            crate::state_machine::snapshot(true)[0].0,
            TaskbarMode::Clear,
        )];
        let pid = bars[0].0.pid();
        // SAFETY: 新 GUID 仅用于测试进程独占的映射和事件，测试不启动探测线程。
        let token: Vec<_> = format!("{:032x}", unsafe { CoCreateGuid().unwrap() }.to_u128())
            .encode_utf16()
            .collect();
        let mut tap = TapBridge {
            enabled: true,
            pid: Some(pid),
            attempts: MAX_ATTEMPTS,
            session: Some(Session::new(pid, &token).unwrap()),
            ..Default::default()
        };
        tap.allow_late_probe();
        assert_eq!(tap.attempts, MAX_ATTEMPTS);
        assert!(tap.update_session(&bars, false, false, false));
        assert_eq!(tap.diagnostics().3, 1);
        assert!(tap.update_session(&bars, false, false, true));
        let session = tap.session.as_ref().unwrap();
        assert_eq!(session.missed, 1);
        assert_eq!(session.sequence, 1);
        let slot = &session.mapping.page().slots[0];
        slot.reply
            .store(slot.request.load(Ordering::Acquire), Ordering::Release);
        assert!(!tap.update_session(&bars, false, false, true));
        assert_eq!(tap.diagnostics().3, 0);
        assert!(!tap.verified(&bars, false));
        tap.session
            .as_ref()
            .unwrap()
            .mapping
            .page()
            .status
            .store(protocol::VERIFIED, Ordering::Release);
        assert!(tap.verified(&bars, false));
        let mut multiple = crate::state_machine::snapshot(true)
            .into_iter()
            .map(|(window, _)| (window, TaskbarMode::Clear))
            .collect::<Vec<_>>();
        if multiple.len() > 1 {
            assert!(!tap.verified(&multiple, false));
            multiple[1..]
                .iter_mut()
                .for_each(|bar| bar.1 = TaskbarMode::Normal);
            assert!(tap.verified(&multiple, false));
        }
        bars[0].1 = TaskbarMode::Normal;
        assert!(tap.update_session(&bars, false, false, false));
        assert!(!tap.verified(&bars, false));
        for attempt in 1..=MAX_ATTEMPTS {
            assert_eq!(
                tap.update_session(&bars, false, false, true),
                attempt < MAX_ATTEMPTS
            );
        }
        assert!(tap.session.is_none() && tap.retiring.is_some());
    }

    #[test]
    fn missing_tap_keeps_the_bridge_in_fallback() {
        let mut tap = TapBridge::default();
        tap.set_enabled(true);
        tap.update(HWND::default(), &[], true, false, false);
        assert!(tap.session.is_none());
    }

    #[test]
    fn disabling_drops_the_session_and_resets_the_attempt() {
        let mut tap = TapBridge {
            enabled: true,
            pid: Some(99),
            attempts: 1,
            ..TapBridge::default()
        };
        tap.set_enabled(false);
        assert!(tap.pid.is_none());
        assert_eq!(tap.attempts, 0);
        assert!(tap.session.is_none());
    }

    #[test]
    fn failed_probe_can_retry_until_the_attempt_limit() {
        let mut tap = TapBridge {
            enabled: true,
            pid: Some(99),
            attempts: 1,
            ..TapBridge::default()
        };
        assert!(tap.retry_pending());
        tap.attempts = MAX_ATTEMPTS;
        assert!(!tap.retry_pending());
        tap.probe = Some(Probe {
            canceled: Arc::new(AtomicBool::new(false)),
            result: mpsc::channel().1,
        });
        tap.allow_late_probe();
        assert_eq!(tap.attempts, MAX_ATTEMPTS);
        tap.probe = None;
        tap.allow_late_probe();
        tap.allow_late_probe();
        assert_eq!(tap.attempts, MAX_ATTEMPTS - 1);
        assert!(tap.retry_pending());
        tap.reset();
        assert!(!tap.retry_pending());
    }

    #[test]
    fn controller_serializes_the_expected_mode() {
        assert_eq!(
            Mode::decode(as_mode(TaskbarMode::Acrylic, true).encode(1)),
            Some(Mode::AcrylicLight)
        );
    }
}
