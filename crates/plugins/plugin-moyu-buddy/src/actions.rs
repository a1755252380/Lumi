//! Windows 原生执行器：精准 Core Audio 静音、无痕隐身/最小化/强关进程、
//! 瞬间置顶工作软件、兜底软件自动拉起，以及完整现场快照恢复。

use std::{
    collections::HashSet,
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
};

use windows::{
    Win32::{
        Foundation::{BOOL, CloseHandle, HWND, LPARAM, TRUE, WPARAM},
        Media::Audio::{
            Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator, MMDeviceEnumerator, eMultimedia,
            eRender,
        },
        System::{
            Com::{
                CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
            },
            Threading::{
                AttachThreadInput, GetCurrentThreadId, OpenProcess, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            },
        },
        UI::WindowsAndMessaging::{
            BringWindowToTop, EnumWindows, GWL_EXSTYLE, GetForegroundWindow, GetWindowLongW,
            GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow,
            IsWindowVisible, IsZoomed, PostMessageW, SW_HIDE, SW_MINIMIZE, SW_RESTORE, SW_SHOW,
            SW_SHOWMAXIMIZED, SetForegroundWindow, ShowWindow, WM_CLOSE, WS_EX_TOOLWINDOW,
        },
    },
    core::{PWSTR, w},
};

use crate::config::MoyuConfig;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const DETACHED_PROCESS: u32 = 0x0000_0008;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

#[derive(Clone, Debug)]
pub struct WindowInfo {
    pub hwnd: isize,
    pub title: String,
    pub process_name: String,
    pub exe_path: String,
}

#[derive(Clone, Debug)]
pub struct TriggerSummary {
    pub switched_to: Option<String>,
    pub closed_count: usize,
    pub hidden_count: usize,
    pub muted: bool,
}

#[derive(Clone, Debug)]
pub struct RestoreSummary {
    pub restored_windows: usize,
    pub reopened_apps: usize,
    pub audio_restored: bool,
}

#[derive(Clone, Debug)]
struct HiddenWindowSnapshot {
    hwnd: isize,
    hide_mode: bool,
    was_maximized: bool,
    was_foreground: bool,
}

/// 枚举当前桌面上所有可见且有标题的非工具顶层窗口。
pub fn list_visible_windows() -> Vec<WindowInfo> {
    let mut list: Vec<WindowInfo> = Vec::new();
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() {
                return TRUE;
            }
            let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
                return TRUE;
            }
            let len = GetWindowTextLengthW(hwnd);
            if len <= 0 {
                return TRUE;
            }
            let mut buf = vec![0u16; (len as usize) + 2];
            let copied = GetWindowTextW(hwnd, &mut buf);
            let title = String::from_utf16_lossy(&buf[..copied as usize])
                .trim()
                .to_owned();
            if title.is_empty() {
                return TRUE;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let (process_name, exe_path) = query_process_image(pid);
            let out = &mut *(lparam.0 as *mut Vec<WindowInfo>);
            out.push(WindowInfo {
                hwnd: hwnd.0 as isize,
                title,
                process_name,
                exe_path,
            });
            TRUE
        }
    }

    unsafe {
        let ptr = (&mut list as *mut Vec<WindowInfo>) as isize;
        let _ = EnumWindows(Some(enum_proc), LPARAM(ptr));
    }
    list
}

fn query_process_image(pid: u32) -> (String, String) {
    if pid == 0 {
        return (String::new(), String::new());
    }
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return (String::new(), String::new());
        };
        let mut buf = vec![0u16; 1024];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut size,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if !ok || size == 0 {
            return (String::new(), String::new());
        }
        let full = String::from_utf16_lossy(&buf[..size as usize]);
        let name = Path::new(&full)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_owned();
        (name, full)
    }
}

/// 绕过 Windows 前台焦点拦截，瞬间将目标窗口置顶。
pub fn force_foreground_window(hwnd_raw: isize, maximize: bool) -> bool {
    let hwnd = HWND(hwnd_raw as *mut _);
    unsafe {
        if !IsWindow(hwnd).as_bool() {
            return false;
        }
        let fg = GetForegroundWindow();
        let cur_tid = GetCurrentThreadId();
        let fg_tid = if !fg.0.is_null() {
            GetWindowThreadProcessId(fg, None)
        } else {
            0
        };
        let target_tid = GetWindowThreadProcessId(hwnd, None);

        let attached_fg =
            fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(cur_tid, fg_tid, true).as_bool();
        let attached_target = target_tid != 0
            && target_tid != cur_tid
            && AttachThreadInput(cur_tid, target_tid, true).as_bool();

        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = ShowWindow(hwnd, if maximize { SW_SHOWMAXIMIZED } else { SW_SHOW });
        let _ = BringWindowToTop(hwnd);
        let ok = SetForegroundWindow(hwnd).as_bool();

        if attached_target {
            let _ = AttachThreadInput(cur_tid, target_tid, false);
        }
        if attached_fg {
            let _ = AttachThreadInput(cur_tid, fg_tid, false);
        }
        ok
    }
}

/// Core Audio 精准静音读写（不模拟按键，绝不反向取消静音）。
fn with_endpoint_volume<T>(f: impl FnOnce(&IAudioEndpointVolume) -> Option<T>) -> Option<T> {
    unsafe {
        let com_owned = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let res = (|| {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            let device = enumerator
                .GetDefaultAudioEndpoint(eRender, eMultimedia)
                .ok()?;
            let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None).ok()?;
            f(&volume)
        })();
        if com_owned {
            CoUninitialize();
        }
        res
    }
}

pub fn get_system_mute() -> Option<bool> {
    with_endpoint_volume(|v| unsafe { v.GetMute().ok().map(|b| b.as_bool()) })
}

pub fn set_system_mute(mute: bool) -> bool {
    with_endpoint_volume(|v| unsafe { v.SetMute(mute, std::ptr::null()).ok().map(|_| true) })
        .unwrap_or(false)
}

pub struct BossActionExecutor {
    preview_title: String,
    hidden_snapshots: Vec<HiddenWindowSnapshot>,
    closed_exe_paths: Vec<String>,
    muted_by_us: bool,
    prev_mute_state: Option<bool>,
}

impl BossActionExecutor {
    pub fn new(preview_title: impl Into<String>) -> Self {
        Self {
            preview_title: preview_title.into(),
            hidden_snapshots: Vec::new(),
            closed_exe_paths: Vec::new(),
            muted_by_us: false,
            prev_mute_state: None,
        }
    }

    /// 检查当前是否有黑名单摸鱼窗口正在运行（供“仅摸鱼时触发”防误触使用）。
    pub fn has_moyu_window_running(&self, cfg: &MoyuConfig) -> bool {
        let kws = cfg.moyu_keyword_list();
        if kws.is_empty() {
            return false;
        }
        let self_title = self.preview_title.to_lowercase();
        list_visible_windows().into_iter().any(|w| {
            if w.title.to_lowercase().contains(&self_title) {
                return false;
            }
            let hay = format!("{} {}", w.title, w.process_name).to_lowercase();
            kws.iter().any(|kw| hay.contains(kw))
        })
    }

    pub fn trigger(&mut self, cfg: &MoyuConfig) -> TriggerSummary {
        let fg_hwnd = unsafe { GetForegroundWindow().0 as isize };
        let windows = list_visible_windows();
        let self_title = self.preview_title.to_lowercase();

        // 1. 精准静音（记住触发前状态，便于恢复原样）
        let mut muted = false;
        if cfg.mute_system_audio {
            if !self.muted_by_us {
                self.prev_mute_state = get_system_mute();
            }
            muted = set_system_mute(true);
            if muted {
                self.muted_by_us = true;
            }
        }

        // 2. 处置摸鱼黑名单窗口（隐身 / 最小化 / 关闭进程树）
        let hide_kws = cfg.moyu_keyword_list();
        let mut hidden_count = 0usize;
        let mut closed_count = 0usize;
        let mut killed_procs: HashSet<String> = HashSet::new();

        for win in &windows {
            if win.title.to_lowercase().contains(&self_title) {
                continue;
            }
            let hay = format!("{} {}", win.title, win.process_name).to_lowercase();
            if !hide_kws.iter().any(|kw| hay.contains(kw)) {
                continue;
            }

            let hwnd = HWND(win.hwnd as *mut _);
            match cfg.moyu_action.as_str() {
                "close" => {
                    if !win.exe_path.is_empty() && !self.closed_exe_paths.contains(&win.exe_path) {
                        self.closed_exe_paths.push(win.exe_path.clone());
                    }
                    if cfg.force_kill_on_close && !win.process_name.is_empty() {
                        let proc_low = win.process_name.to_lowercase();
                        if killed_procs.insert(proc_low) {
                            let _ = Command::new("taskkill")
                                .args(["/F", "/IM", &win.process_name, "/T"])
                                .stdout(Stdio::null())
                                .stderr(Stdio::null())
                                .creation_flags(CREATE_NO_WINDOW)
                                .status();
                        }
                    } else {
                        unsafe {
                            let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                    }
                    closed_count += 1;
                }
                mode => {
                    let hide_mode = mode == "hide";
                    let was_maximized = unsafe { IsZoomed(hwnd).as_bool() };
                    let was_foreground = win.hwnd == fg_hwnd;
                    unsafe {
                        let _ = ShowWindow(hwnd, if hide_mode { SW_HIDE } else { SW_MINIMIZE });
                    }
                    if !self.hidden_snapshots.iter().any(|s| s.hwnd == win.hwnd) {
                        self.hidden_snapshots.push(HiddenWindowSnapshot {
                            hwnd: win.hwnd,
                            hide_mode,
                            was_maximized,
                            was_foreground,
                        });
                    }
                    hidden_count += 1;
                }
            }
        }

        // 3. 按优先级查找已打开的工作软件并瞬间置顶最大化
        let mut switched_to: Option<String> = None;
        for kw in cfg.work_keyword_list() {
            for win in &windows {
                if win.title.to_lowercase().contains(&self_title) {
                    continue;
                }
                let hay = format!("{} {}", win.title, win.process_name).to_lowercase();
                if hay.contains(&kw) && force_foreground_window(win.hwnd, true) {
                    switched_to = Some(format!("{} ({})", win.title, win.process_name));
                    break;
                }
            }
            if switched_to.is_some() {
                break;
            }
        }

        // 4. 工作软件都未打开时，自动启动兜底软件
        let fallback_app = cfg.fallback_app_path.trim();
        if switched_to.is_none() && !fallback_app.is_empty() && Path::new(fallback_app).exists() {
            let args = cfg.fallback_args_list();
            if Command::new(fallback_app)
                .args(&args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
                .spawn()
                .is_ok()
            {
                let name = Path::new(fallback_app)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(fallback_app);
                switched_to = Some(format!("已拉起兜底软件：{name}"));
            }
        }

        // 5. 兜底网页
        let fallback_url = cfg.fallback_url.trim();
        if switched_to.is_none() && !fallback_url.is_empty() {
            open_url_fallback(fallback_url);
            switched_to = Some(format!("兜底网页：{fallback_url}"));
        }

        TriggerSummary {
            switched_to,
            closed_count,
            hidden_count,
            muted,
        }
    }

    /// 一键恢复原样：还原全部隐藏/最小化窗口与前台焦点、还原静音、可选重开被关程序。
    pub fn restore(&mut self, reopen_closed: bool) -> RestoreSummary {
        let mut restored_windows = 0usize;
        let mut fg_candidate: Option<HiddenWindowSnapshot> = None;

        for snap in self.hidden_snapshots.drain(..) {
            let hwnd = HWND(snap.hwnd as *mut _);
            unsafe {
                if !IsWindow(hwnd).as_bool() {
                    continue;
                }
                let cmd = if snap.was_maximized {
                    SW_SHOWMAXIMIZED
                } else if snap.hide_mode {
                    SW_SHOW
                } else {
                    SW_RESTORE
                };
                let _ = ShowWindow(hwnd, cmd);
            }
            restored_windows += 1;
            if snap.was_foreground || fg_candidate.is_none() {
                fg_candidate = Some(snap);
            }
        }

        if let Some(fg) = fg_candidate {
            force_foreground_window(fg.hwnd, fg.was_maximized);
        }

        let mut reopened_apps = 0usize;
        let closed_list = std::mem::take(&mut self.closed_exe_paths);
        if reopen_closed {
            for exe in closed_list {
                if Path::new(&exe).exists()
                    && Command::new(&exe)
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
                        .spawn()
                        .is_ok()
                {
                    reopened_apps += 1;
                }
            }
        }

        let mut audio_restored = false;
        if self.muted_by_us {
            if self.prev_mute_state == Some(false) {
                audio_restored = set_system_mute(false);
            }
            self.muted_by_us = false;
            self.prev_mute_state = None;
        }

        RestoreSummary {
            restored_windows,
            reopened_apps,
            audio_restored,
        }
    }
}

fn open_url_fallback(url: &str) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let mut wide: Vec<u16> = url.encode_utf16().collect();
    wide.push(0);
    unsafe {
        let _ = ShellExecuteW(
            HWND::default(),
            w!("open"),
            windows::core::PCWSTR(wide.as_ptr()),
            windows::core::PCWSTR::null(),
            windows::core::PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}
