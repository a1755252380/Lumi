//! 仅对已验证的 Explorer 任务栏启用增强。保留最近配置，暂停不写配置文件。
use super::*;
use lumi_core::settings_ipc::*;
use std::sync::mpsc::{Receiver, TryRecvError};
use windows::{
    Win32::{
        Foundation::{CloseHandle, RECT},
        Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromRect},
        System::{Diagnostics::ToolHelp::*, SystemInformation::GetWindowsDirectoryW},
    },
    core::w,
};

pub(super) const CHECK_TIMER: usize = 47;
const RETRY_MS: &[u32] = &[750, 1500, 3000, 6000, 15000, 30000];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Identity {
    hwnd: usize,
    pid: u32,
    visible: bool,
}

fn primary() -> Option<Identity> {
    // SAFETY: 仅查询顶层任务栏窗口，不向跨进程窗口同步发送消息。
    unsafe {
        let hwnd = FindWindowW(w!("Shell_TrayWnd"), None).ok()?;
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let mut rect = RECT::default();
        GetWindowRect(hwnd, &mut rect).ok()?;
        let visible = IsWindowVisible(hwnd).as_bool()
            && rect.right > rect.left
            && rect.bottom > rect.top
            && !MonitorFromRect(&rect, MONITOR_DEFAULTTONULL).is_invalid();
        (pid != 0).then_some(Identity {
            hwnd: hwnd.0 as usize,
            pid,
            visible,
        })
    }
}

fn classify(shell: Option<u32>, bar: Identity, explorer: Option<bool>, autohide: bool) -> usize {
    match (shell, explorer) {
        (_, Some(false)) => TASKBAR_REPLACED,
        (Some(pid), Some(true)) if pid == bar.pid && (bar.visible || autohide) => 0,
        _ => TASKBAR_UNKNOWN,
    }
}

fn probe(bar: Identity) -> usize {
    let hwnd = HWND(bar.hwnd as *mut _);
    let mut dir = [0u16; 512];
    // SAFETY: API 只向给定切片写入 Windows 目录，不依赖可修改的环境变量。
    let len = unsafe { GetWindowsDirectoryW(Some(&mut dir)) } as usize;
    let explorer = (len > 0 && len < dir.len())
        .then(|| {
            let expected = format!(r"{}\explorer.exe", String::from_utf16_lossy(&dir[..len]));
            state_machine::process_image(hwnd).map(|image| image.eq_ignore_ascii_case(&expected))
        })
        .flatten();
    let result = classify(
        tap_bridge::shell_pid(),
        bar,
        explorer,
        !bar.visible && explorer == Some(true) && effects::system_autohide_enabled(),
    );
    if result == 0 && enhanced(bar.pid) {
        TASKBAR_ENHANCED
    } else {
        result
    }
}

// 仅把 Explorer 内已加载的已知增强模块当作提示依据；未识别或读取失败不阻止原生功能。
fn enhanced(pid: u32) -> bool {
    // SAFETY: 快照句柄仅本线程使用并在枚举结束后关闭，模块名不出进程。
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, pid) else {
            return false;
        };
        let mut entry = MODULEENTRY32W {
            dwSize: size_of::<MODULEENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Module32FirstW(snapshot, &mut entry).is_ok();
        let mut found = false;
        while ok {
            let n = entry
                .szModule
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szModule.len());
            let name = String::from_utf16_lossy(&entry.szModule[..n]).to_ascii_lowercase();
            if matches!(
                name.as_str(),
                "explorerpatcher.amd64.dll"
                    | "explorerpatcher.arm64.dll"
                    | "startallbackx64.dll"
                    | "startallbackarm64.dll"
            ) {
                found = true;
                break;
            }
            ok = Module32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
        found
    }
}

#[derive(Default)]
pub(super) struct Guard {
    pub(super) request: Option<(Taskbar, bool, bool)>,
    verified: Option<Identity>,
    pending: Option<(Identity, Receiver<usize>)>,
    retry: usize,
    observed: Option<Option<Identity>>,
    started: Option<Instant>,
    status: usize,
}

impl Guard {
    pub(super) fn allowed(&self) -> bool {
        self.verified.is_some()
    }

    pub(super) fn reset(&mut self, host: HWND) {
        let _ = unsafe { KillTimer(host, CHECK_TIMER) };
        *self = Self::default();
    }
}

impl TaskbarController {
    /// 宿主据此同步鼠标钩子与提示。检测结果不改变用户开关。
    pub fn compatibility_status(&self) -> usize {
        self.guard.status
    }

    pub(super) fn check_environment(&mut self, force: bool) {
        if self.guard.request.is_none() {
            return;
        }
        let bar = primary();
        // 窗口移动等高频事件只比较身份，环境未变化时不反复创建检测线程。
        let changed = self.guard.observed != Some(bar);
        self.guard.observed = Some(bar);
        if changed {
            self.guard.retry = 0;
        }
        let same = self.guard.verified.is_some() && self.guard.verified == bar;
        if !same {
            self.guard.verified = None;
            self.effects = None;
            self.runtime = None;
            if self.guard.status == 0 || self.guard.status == TASKBAR_ENHANCED {
                self.guard.status = TASKBAR_CHECKING;
            }
        }
        if self.guard.pending.is_some() || (!force && !changed) {
            return;
        }
        self.guard.started = Some(Instant::now());
        let _ = unsafe { KillTimer(self.host, CHECK_TIMER) };
        let Some(bar) = bar else {
            self.retry_check(TASKBAR_UNKNOWN);
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        if std::thread::Builder::new()
            .name("taskbar-compatibility".into())
            .spawn(move || {
                let _ = tx.send(probe(bar));
            })
            .is_err()
            || unsafe { SetTimer(self.host, CHECK_TIMER, 80, None) } == 0
        {
            self.retry_check(TASKBAR_UNKNOWN);
            return;
        }
        self.guard.pending = Some((bar, rx));
    }

    fn retry_check(&mut self, status: usize) {
        self.guard.verified = None;
        self.effects = None;
        self.runtime = None;
        let step = self.guard.retry;
        // 登录和 Explorer 重启时窗口、进程和布局会分阶段就绪。
        if step >= 3 || status == TASKBAR_REPLACED {
            self.guard.status = status;
        } else {
            self.guard.status = TASKBAR_CHECKING;
        }
        if let Some(&delay) = RETRY_MS.get(step) {
            self.guard.retry += 1;
            if unsafe { SetTimer(self.host, CHECK_TIMER, delay, None) } == 0 {
                self.guard.status = status;
            }
        }
    }

    pub(super) fn finish_check(&mut self) {
        let Some((bar, rx)) = &self.guard.pending else {
            let _ = unsafe { KillTimer(self.host, CHECK_TIMER) };
            self.check_environment(true);
            return;
        };
        let status = match rx.try_recv() {
            Ok(status) => status,
            Err(TryRecvError::Empty)
                if self
                    .guard
                    .started
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(4)) =>
            {
                return;
            }
            Err(_) => TASKBAR_UNKNOWN,
        };
        let bar = *bar;
        let _ = unsafe { KillTimer(self.host, CHECK_TIMER) };
        self.guard.pending = None;
        // 旧窗口的结果不可授权新窗口，即使重建发生在检测过程中。
        if primary() != Some(bar) {
            self.check_environment(true);
            return;
        }
        if !matches!(status, 0 | TASKBAR_ENHANCED) {
            self.retry_check(status);
            return;
        }
        let resume = self.guard.verified != Some(bar);
        self.guard.verified = Some(bar);
        self.guard.status = status;
        self.guard.retry = 0;
        if resume && let Some((config, game, light)) = self.guard.request.clone() {
            self.apply_config(&config, game, light);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "只读检测当前登录桌面的 Explorer 任务栏"]
    fn live_compatibility_probe() {
        let bar = primary().expect("没有主任务栏");
        let status = probe(bar);
        assert!(matches!(status, 0 | TASKBAR_ENHANCED), "检测状态 {status}");
    }

    #[test]
    fn taskbar_owner_and_visibility_are_independent() {
        let bar = Identity {
            hwnd: 1,
            pid: 7,
            visible: true,
        };
        assert_eq!(classify(Some(7), bar, Some(true), false), 0);
        assert_eq!(classify(Some(7), bar, Some(false), true), TASKBAR_REPLACED);
        assert_eq!(classify(Some(8), bar, Some(true), false), TASKBAR_UNKNOWN);
        assert_eq!(classify(None, bar, None, false), TASKBAR_UNKNOWN);
        let hidden = Identity {
            visible: false,
            ..bar
        };
        assert_eq!(
            classify(Some(7), hidden, Some(true), false),
            TASKBAR_UNKNOWN
        );
        assert_eq!(classify(Some(7), hidden, Some(true), true), 0);
    }
}
