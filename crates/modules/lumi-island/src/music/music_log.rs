//! 音乐兼容诊断：记录当前播放器版本，以及进度、跳转等适配层的状态变化（只在变化时写一行）。
use std::{collections::HashMap, sync::Mutex};

/// 系统媒体会话的来源 → 播放器可执行文件名。
pub fn player_exe(source: &str) -> Option<&'static str> {
    Some(match source.to_ascii_lowercase().as_str() {
        "kugou" | "kugou.exe" => "KuGou.exe",
        "cloudmusic.exe" => "cloudmusic.exe",
        "qqmusic" | "qqmusic.exe" | "tencent.qqmusic" => "QQMusic.exe",
        "汽水音乐" | "sodamusic.exe" => "SodaMusic.exe",
        "spotify" | "spotify.exe" => "Spotify.exe",
        "kwmusic.exe" => "kwmusic.exe",
        "bodian_pc.exe" => "bodian_pc.exe",
        _ if super::apple_music::is_source(source) => "AppleMusic.exe",
        _ => return None,
    })
}

/// 同一主题（如「酷狗进度」）只在内容变化时返回真；第一次出现也算变化。
fn changed(topic: &str, state: &str) -> bool {
    static LAST: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let map = last.get_or_insert_with(HashMap::new);
    if map.get(topic).is_some_and(|old| old == state) {
        return false;
    }
    map.insert(topic.to_owned(), state.to_owned());
    true
}

fn write(line: &str) {
    if cfg!(test) {
        return;
    }
    let line = format!(
        "{} {line}\n",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    );
    super::append_log(
        &lumi_core::config::AppConfig::data_dir().join("diagnostics"),
        "lyrics.log",
        &line,
    );
}

/// 记一条状态；与上次相同则不写。
pub fn state(topic: &str, state: &str) {
    if changed(topic, state) {
        write(&format!("{topic} → {state}"));
    }
}

/// 文件版本号（如 20.1.61.28014）；读不到时返回「未知」。
pub fn file_version(path: &str) -> String {
    use windows::{
        Win32::Storage::FileSystem::{
            GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
        },
        core::{HSTRING, w},
    };
    let path = HSTRING::from(path);
    unsafe {
        let size = GetFileVersionInfoSizeW(&path, None);
        if size == 0 || size > 1 << 20 {
            return "未知".into();
        }
        let mut data = vec![0u8; size as usize];
        if GetFileVersionInfoW(&path, 0, size, data.as_mut_ptr().cast()).is_err() {
            return "未知".into();
        }
        let mut info = std::ptr::null_mut();
        let mut length = 0;
        if !VerQueryValueW(data.as_ptr().cast(), w!("\\"), &mut info, &mut length).as_bool()
            || info.is_null()
            || (length as usize) < std::mem::size_of::<VS_FIXEDFILEINFO>()
        {
            return "未知".into();
        }
        let info = &*(info as *const VS_FIXEDFILEINFO);
        format!(
            "{}.{}.{}.{}",
            info.dwFileVersionMS >> 16,
            info.dwFileVersionMS & 0xffff,
            info.dwFileVersionLS >> 16,
            info.dwFileVersionLS & 0xffff
        )
    }
}

/// 当前播放器的版本：每个播放器进程只记一次（播放器重启或升级后会再记）。
pub fn player(source: &str) {
    static SEEN: Mutex<String> = Mutex::new(String::new());
    let Some(exe) = player_exe(source) else {
        return;
    };
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if *seen == exe {
        return;
    }
    *seen = exe.to_owned();
    drop(seen);
    let Some(pid) = super::player_process::pids_named(exe).into_iter().next() else {
        return;
    };
    let Some(path) = super::player_process::image_path(pid) else {
        return;
    };
    let version = file_version(&path);
    super::music_compat::set_version(exe, &version);
    state(&format!("播放器 {exe}"), &format!("版本 {version} (pid {pid})"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_sources_map_to_player_executables() {
        for (source, exe) in [
            ("kugou", "KuGou.exe"),
            ("KuGou.exe", "KuGou.exe"),
            ("cloudmusic.exe", "cloudmusic.exe"),
            ("QQMusic.exe", "QQMusic.exe"),
            ("Tencent.QQMusic", "QQMusic.exe"),
            ("汽水音乐", "SodaMusic.exe"),
            ("Spotify.exe", "Spotify.exe"),
            ("kwmusic.exe", "kwmusic.exe"),
            ("bodian_pc.exe", "bodian_pc.exe"),
            ("AppleInc.AppleMusicWin_nzyj5cx40ttqa!App", "AppleMusic.exe"),
        ] {
            assert_eq!(player_exe(source), Some(exe));
        }
        assert_eq!(player_exe("chrome.exe"), None);
    }

    #[test]
    fn reads_the_version_of_a_system_file() {
        let version = file_version(r"C:\Windows\System32\kernel32.dll");
        assert!(
            version != "未知" && version.split('.').count() == 4,
            "{version}"
        );
    }
}
