//! 每应用 WASAPI 音频会话枚举与音量/静音控制。
//!
//! 仅供宿主桌面混音台组件按需轮询与交互使用；渲染层不直接接触音频 COM。

use std::collections::HashMap;

use windows::Win32::{
    Foundation::{CloseHandle, E_INVALIDARG, ERROR_NOT_FOUND, S_OK},
    Media::Audio::{
        AudioSessionStateActive, AudioSessionStateExpired, IAudioSessionControl,
        IAudioSessionControl2, IAudioSessionEnumerator, IAudioSessionManager2,
        IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, eConsole, eRender,
    },
    System::{
        Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree},
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
    },
};
use windows_core::{Error, Interface, PWSTR, Result};

use crate::ComApartment;

/// 单个应用音频会话的只读快照。
#[derive(Debug, Clone, PartialEq)]
pub struct AudioSession {
    pub id: String,
    pub pid: u32,
    pub app_name: String,
    pub volume: f32,
    pub muted: bool,
    pub active: bool,
}

fn take_string(value: PWSTR) -> Result<String> {
    if value.is_null() {
        return Ok(String::new());
    }
    let result = unsafe { value.to_string() };
    unsafe { CoTaskMemFree(Some(value.0.cast())) };
    Ok(result?)
}

fn process_names_snapshot() -> HashMap<u32, String> {
    let mut map = HashMap::new();
    // SAFETY: 快照句柄仅在当前函数内顺序读取，退出前必定关闭。
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return map;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snapshot, &mut entry);
        while ok.is_ok() {
            let end = entry
                .szExeFile
                .iter()
                .position(|&v| v == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
            let stem = name
                .strip_suffix(".exe")
                .or_else(|| name.strip_suffix(".EXE"))
                .unwrap_or(&name)
                .trim()
                .to_string();
            if !stem.is_empty() {
                map.insert(entry.th32ProcessID, stem);
            }
            ok = Process32NextW(snapshot, &mut entry);
        }
        let _ = CloseHandle(snapshot);
    }
    map
}

fn session_enumerator() -> Result<IAudioSessionEnumerator> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let manager: IAudioSessionManager2 = device.Activate(CLSCTX_INPROC_SERVER, None)?;
        manager.GetSessionEnumerator()
    }
}

fn session_key(control2: &IAudioSessionControl2, pid: u32) -> String {
    let raw = unsafe { control2.GetSessionInstanceIdentifier() }
        .ok()
        .and_then(|s| take_string(s).ok())
        .unwrap_or_default();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        format!("pid:{pid}")
    } else {
        trimmed.to_string()
    }
}

fn resolve_display_name(
    control2: &IAudioSessionControl2,
    pid: u32,
    is_system_sounds: bool,
    process_names: &HashMap<u32, String>,
) -> String {
    if is_system_sounds {
        return "系统声音".to_string();
    }
    let display = unsafe { control2.GetDisplayName() }
        .ok()
        .and_then(|s| take_string(s).ok())
        .unwrap_or_default();
    let trimmed = display.trim();
    // 跳过 `@%SystemRoot%\...` 资源引用字符串，回退到进程名更直观。
    if !trimmed.is_empty() && !trimmed.starts_with('@') {
        return trimmed.to_string();
    }
    if let Some(name) = process_names.get(&pid) {
        return name.clone();
    }
    format!("进程 {pid}")
}

/// 枚举默认播放设备上的非过期应用音频会话，活跃会话排在前面。
pub fn list_audio_sessions() -> Result<Vec<AudioSession>> {
    let _com = ComApartment::initialize()?;
    let sessions = match session_enumerator() {
        Ok(list) => list,
        Err(error) if error.code() == ERROR_NOT_FOUND.to_hresult() => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let count = unsafe { sessions.GetCount()? };
    let process_names = process_names_snapshot();
    let mut out = Vec::new();
    let mut seen_ids = std::collections::HashSet::new();

    for index in 0..count {
        let Ok(control): Result<IAudioSessionControl> = (unsafe { sessions.GetSession(index) })
        else {
            continue;
        };
        let Ok(state) = (unsafe { control.GetState() }) else {
            continue;
        };
        if state == AudioSessionStateExpired {
            continue;
        }
        let Ok(control2): Result<IAudioSessionControl2> = control.cast() else {
            continue;
        };
        let Ok(simple): Result<ISimpleAudioVolume> = control.cast() else {
            continue;
        };
        let pid = unsafe { control2.GetProcessId() }.unwrap_or(0);
        let is_system_sounds = unsafe { control2.IsSystemSoundsSession() } == S_OK;
        let id = session_key(&control2, pid);
        if !seen_ids.insert(id.clone()) {
            continue;
        }
        let volume = unsafe { simple.GetMasterVolume() }
            .unwrap_or(1.0)
            .clamp(0.0, 1.0);
        let muted = unsafe { simple.GetMute() }.map(|b| b.as_bool()).unwrap_or(false);
        let app_name = resolve_display_name(&control2, pid, is_system_sounds, &process_names);
        out.push(AudioSession {
            id,
            pid,
            app_name,
            volume,
            muted,
            active: state == AudioSessionStateActive,
        });
    }

    // 活跃会话优先，其余按显示名稳定排序，避免列表每帧抖动。
    out.sort_by(|a, b| {
        b.active
            .cmp(&a.active)
            .then_with(|| a.app_name.to_lowercase().cmp(&b.app_name.to_lowercase()))
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(out)
}

fn find_session_volume(session_id: &str) -> Result<Option<ISimpleAudioVolume>> {
    if session_id.trim().is_empty() || session_id.contains('\0') {
        return Err(Error::new(E_INVALIDARG, "Invalid audio session ID"));
    }
    let sessions = session_enumerator()?;
    let count = unsafe { sessions.GetCount()? };
    for index in 0..count {
        let Ok(control) = (unsafe { sessions.GetSession(index) }) else {
            continue;
        };
        let Ok(control2): Result<IAudioSessionControl2> = control.cast() else {
            continue;
        };
        let pid = unsafe { control2.GetProcessId() }.unwrap_or(0);
        if session_key(&control2, pid) == session_id {
            return Ok(Some(control.cast()?));
        }
    }
    Ok(None)
}

/// 设置指定应用音频会话的音量（`0.0..=1.0`）。
pub fn set_session_volume(session_id: &str, volume: f32) -> Result<bool> {
    if !volume.is_finite() {
        return Err(Error::new(E_INVALIDARG, "Invalid audio session volume"));
    }
    let _com = ComApartment::initialize()?;
    let Some(simple) = find_session_volume(session_id)? else {
        return Ok(false);
    };
    unsafe { simple.SetMasterVolume(volume.clamp(0.0, 1.0), std::ptr::null())? };
    Ok(true)
}

/// 设置指定应用音频会话的静音状态。
pub fn set_session_mute(session_id: &str, muted: bool) -> Result<bool> {
    let _com = ComApartment::initialize()?;
    let Some(simple) = find_session_volume(session_id)? else {
        return Ok(false);
    };
    unsafe { simple.SetMute(muted, std::ptr::null())? };
    Ok(true)
}
