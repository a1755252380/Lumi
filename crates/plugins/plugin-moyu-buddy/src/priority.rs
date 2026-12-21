//! 在工作线程判断摄像头是否应让给系统或其他应用。绝不修改系统隐私设置。
use std::time::{Duration, Instant};
use windows::{
    Win32::System::{RemoteDesktop::*, StationsAndDesktops::*},
    core::PWSTR,
};

pub(super) fn interactive() -> bool {
    let mut ptr = PWSTR::null();
    let mut len = 0;
    // SAFETY: WTS 分配的缓冲只在校验长度和级别后读取，离开前归还给 WTS。
    unsafe {
        if WTSQuerySessionInformationW(
            WTS_CURRENT_SERVER_HANDLE,
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut ptr,
            &mut len,
        )
        .is_err()
            || ptr.is_null()
        {
            return false;
        }
        let active = if len as usize >= size_of::<WTSINFOEXW>() {
            let info = &*ptr.0.cast::<WTSINFOEXW>();
            info.Level == 1
                && info.Data.WTSInfoExLevel1.SessionState == WTSActive
                && info.Data.WTSInfoExLevel1.SessionFlags == WTS_SESSIONSTATE_UNLOCK as i32
        } else {
            false
        };
        WTSFreeMemory(ptr.0.cast());
        if !active {
            return false;
        }
        // 锁屏切换及安全桌面期间 WTS 状态可能滞后，只允许正常交互桌面。
        let Ok(desktop) = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS)
        else {
            return false;
        };
        let mut name = [0u16; 128];
        let ok = GetUserObjectInformationW(
            windows::Win32::Foundation::HANDLE(desktop.0),
            UOI_NAME,
            Some(name.as_mut_ptr().cast()),
            size_of_val(&name) as u32,
            None,
        )
        .is_ok();
        let _ = CloseDesktop(desktop);
        ok && String::from_utf16_lossy(name.split(|&c| c == 0).next().unwrap_or_default())
            .eq_ignore_ascii_case("Default")
    }
}
#[derive(Default)]
pub struct Priority {
    next_probe: Option<Instant>,
    other: bool,
    resume: Option<Instant>,
}
impl Priority {
    pub fn reason(&mut self, now: Instant) -> Option<&'static str> {
        let unlocked = interactive();
        if !unlocked {
            self.next_probe = None;
        }
        if unlocked && self.next_probe.is_none_or(|t| now >= t) {
            self.next_probe = Some(now + Duration::from_millis(300));
            let executable = std::env::current_exe().ok();
            let name = executable
                .as_deref()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .unwrap_or("plugin-moyu-buddy.exe");
            self.other = lumi_core::capability_usage::camera_active(&[name]);
        }
        self.decide(now, unlocked, self.other)
    }
    fn decide(&mut self, now: Instant, unlocked: bool, other: bool) -> Option<&'static str> {
        if !unlocked || other {
            self.resume = Some(now + Duration::from_secs(3));
            return Some(if !unlocked {
                "已让出摄像头 · 等待系统解锁"
            } else {
                "已让出摄像头 · 等待其他应用结束使用"
            });
        }
        if self.resume.is_some_and(|t| now < t) {
            return Some("摄像头已空闲 · 即将恢复望风");
        }
        self.resume = None;
        None
    }
}

#[test]
fn waits_for_stable_idle_after_app_or_lock() {
    let t = Instant::now();
    let mut gate = Priority::default();
    assert!(gate.decide(t, true, false).is_none());
    assert!(gate.decide(t, true, true).is_some());
    assert!(
        gate.decide(t + Duration::from_secs(2), true, false)
            .is_some()
    );
    assert!(
        gate.decide(t + Duration::from_secs(2), false, false)
            .is_some()
    );
    assert!(
        gate.decide(t + Duration::from_secs(4), true, false)
            .is_some()
    );
    assert!(
        gate.decide(t + Duration::from_secs(5), true, false)
            .is_none()
    );
}

#[test]
fn desktop_probe_is_read_only() {
    let mut gate = Priority::default();
    let result = gate.reason(Instant::now());
    assert_eq!(result.is_some(), gate.resume.is_some());
}
