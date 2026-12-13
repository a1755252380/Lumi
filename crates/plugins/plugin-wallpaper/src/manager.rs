use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;
use windows::Win32::Foundation::{CloseHandle, HANDLE, MAX_PATH, RECT};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Shell::{DesktopWallpaper, IDesktopWallpaper};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const DEFAULT_STEAM_WORKSHOP: &str =
    r"C:\Program Files (x86)\Steam\steamapps\workshop\content\431960";
const DEFAULT_PUBLIC_PICTURES: &str = r"C:\Users\Public\Pictures";

/// 顶部中央区域平均相对亮度高于该阈值时建议切为浅色岛。
pub const LUMA_LIGHT_THRESHOLD: f32 = 0.58;

#[derive(Debug, Clone)]
pub struct WallpaperEntry {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub is_we: bool,
    /// WE 指向 `project.json`，原生指向图片文件。
    pub target_path: PathBuf,
    /// 缩略图路径（用于面板展示与顶部取色）。
    pub preview_path: PathBuf,
}

#[derive(Deserialize)]
struct WeProjectJson {
    title: Option<String>,
    preview: Option<String>,
    #[serde(rename = "type")]
    wp_type: Option<String>,
}

pub struct WallpaperManager {
    we_exe_path: Option<PathBuf>,
    we_workshop_dir: Option<PathBuf>,
    native_dir: Option<PathBuf>,
    include_we_builtins: bool,
}

impl WallpaperManager {
    pub fn new(
        we_workshop_dir: Option<PathBuf>,
        native_dir: Option<PathBuf>,
        include_we_builtins: bool,
    ) -> Self {
        let mut mgr = Self {
            we_exe_path: None,
            we_workshop_dir,
            native_dir,
            include_we_builtins,
        };
        mgr.refresh_we_status();
        mgr
    }

    pub fn update_dirs(&mut self, we_workshop_dir: Option<PathBuf>, native_dir: Option<PathBuf>) {
        self.we_workshop_dir = we_workshop_dir;
        self.native_dir = native_dir;
    }

    pub fn set_include_we_builtins(&mut self, include: bool) {
        self.include_we_builtins = include;
    }

    /// 检测后台是否运行着 `wallpaper64.exe` / `wallpaper32.exe`，并缓存其可执行路径。
    pub fn refresh_we_status(&mut self) -> bool {
        self.we_exe_path = find_wallpaper_engine_exe();
        self.we_exe_path.is_some()
    }

    pub fn is_we_running(&self) -> bool {
        self.we_exe_path.is_some()
    }

    pub fn resolved_we_workshop_dir(&self) -> PathBuf {
        if let Some(dir) = &self.we_workshop_dir
            && !dir.as_os_str().is_empty()
            && dir.is_dir()
        {
            return dir.clone();
        }
        if let Some(exe) = &self.we_exe_path
            && let Some(inferred) = infer_workshop_dir_from_exe(exe)
            && inferred.is_dir()
        {
            return inferred;
        }
        PathBuf::from(DEFAULT_STEAM_WORKSHOP)
    }

    pub fn resolved_native_dir(&self) -> PathBuf {
        if let Some(dir) = &self.native_dir
            && !dir.as_os_str().is_empty()
            && dir.is_dir()
        {
            return dir.clone();
        }
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            let pictures = PathBuf::from(profile).join("Pictures");
            if pictures.is_dir() {
                return pictures;
            }
        }
        PathBuf::from(DEFAULT_PUBLIC_PICTURES)
    }

    /// WE 运行时扫描创意工坊和自制项目（默认排除官方内置壁纸，可在设置中开启），否则扫描本地静态目录。
    pub fn list_wallpapers(&self) -> Vec<WallpaperEntry> {
        let mut items =
            if let Some(install_dir) = self.we_exe_path.as_deref().and_then(Path::parent) {
                let mut entries = Self::scan_we_projects(&self.resolved_we_workshop_dir(), "");
                let projects = install_dir.join("projects");
                if self.include_we_builtins {
                    entries.extend(Self::scan_we_projects(
                        &projects.join("defaultprojects"),
                        "builtin:",
                    ));
                }
                entries.extend(Self::scan_we_projects(
                    &projects.join("myprojects"),
                    "local:",
                ));
                entries
            } else {
                self.scan_native_folder()
            };
        items.sort_by_cached_key(|entry| (entry.title.to_lowercase(), entry.id.clone()));
        items
    }

    fn scan_we_projects(dir_root: &Path, id_prefix: &str) -> Vec<WallpaperEntry> {
        let mut items = Vec::new();
        let Ok(entries) = fs::read_dir(dir_root) else {
            return items;
        };

        for entry in entries.flatten() {
            let dir = entry.path();
            let project_file = dir.join("project.json");
            if !project_file.is_file() {
                continue;
            }
            if let Ok(raw) = fs::read_to_string(&project_file)
                && let Ok(meta) = serde_json::from_str::<WeProjectJson>(&raw)
            {
                let preview_name = meta.preview.unwrap_or_else(|| "preview.jpg".into());
                let preview_path = dir.join(preview_name);
                items.push(WallpaperEntry {
                    id: format!(
                        "{id_prefix}{}",
                        dir.file_name().unwrap_or_default().to_string_lossy()
                    ),
                    title: meta.title.unwrap_or_else(|| "未命名动态壁纸".into()),
                    subtitle: meta.wp_type.unwrap_or_else(|| "Scene".into()),
                    is_we: true,
                    target_path: project_file,
                    preview_path,
                });
            }
        }
        items
    }

    fn scan_native_folder(&self) -> Vec<WallpaperEntry> {
        let mut items = Vec::new();
        let dir_root = self.resolved_native_dir();
        let Ok(entries) = fs::read_dir(&dir_root) else {
            return items;
        };

        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp") {
                let title = path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();
                items.push(WallpaperEntry {
                    id: path.to_string_lossy().into(),
                    title,
                    subtitle: "原生静态".into(),
                    is_we: false,
                    target_path: path.clone(),
                    preview_path: path,
                });
            }
        }
        items
    }

    /// 应用壁纸：自动分流到 WE CLI 或 Windows COM `IDesktopWallpaper`。
    pub fn apply(&self, entry: &WallpaperEntry) -> Result<(), String> {
        if entry.is_we {
            self.we_apply(entry, None)
        } else {
            Self::set_native_wallpaper(&entry.target_path)
        }
    }

    pub fn we_apply(&self, entry: &WallpaperEntry, monitor: Option<u32>) -> Result<(), String> {
        self.we_monitor_command("openWallpaper", Some(&entry.target_path), monitor)
    }

    fn we_monitor_command(
        &self,
        command: &str,
        file: Option<&Path>,
        monitor: Option<u32>,
    ) -> Result<(), String> {
        let mut args = vec!["-control", command];
        let file = file.map(Path::to_string_lossy);
        if let Some(file) = &file {
            args.extend(["-file", file]);
        }
        let monitor = monitor.map(|index| index.to_string());
        if let Some(monitor) = &monitor {
            args.extend(["-monitor", monitor]);
        }
        self.send_we_command(&args)
    }

    /// 无黑框发送 Wallpaper Engine 控制命令。
    pub fn send_we_command(&self, args: &[&str]) -> Result<(), String> {
        let Some(exe) = &self.we_exe_path else {
            return Err("Wallpaper Engine 未运行".into());
        };
        Command::new(exe)
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("WE 命令执行失败: {e}"))?;
        Ok(())
    }

    pub fn we_next(&self) -> Result<(), String> {
        self.we_next_on(None)
    }

    pub fn we_next_on(&self, monitor: Option<u32>) -> Result<(), String> {
        self.we_monitor_command("nextWallpaper", None, monitor)
    }

    pub fn we_set_paused(&self, paused: bool) -> Result<(), String> {
        self.send_we_command(&["-control", if paused { "pause" } else { "play" }])
    }

    pub fn we_set_muted(&self, muted: bool) -> Result<(), String> {
        self.send_we_command(&["-control", if muted { "mute" } else { "unmute" }])
    }

    /// Requires a COM apartment on the calling thread.
    pub fn native_monitors() -> windows::core::Result<Vec<(String, RECT)>> {
        unsafe {
            let desktop: IDesktopWallpaper = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL)?;
            (0..desktop.GetMonitorDevicePathCount()?)
                .map(|index| {
                    let id = desktop.GetMonitorDevicePathAt(index)?;
                    let bounds = desktop.GetMonitorRECT(PCWSTR(id.as_ptr()));
                    let name = id.to_string();
                    CoTaskMemFree(Some(id.as_ptr().cast()));
                    Ok((name?, bounds?))
                })
                .collect()
        }
    }

    pub fn preview_thumbnail(path: &Path) -> Option<(u32, u32, Vec<u8>)> {
        let preview = image::open(path).ok()?.thumbnail(480, 480).into_rgba8();
        Some((preview.width(), preview.height(), preview.into_raw()))
    }

    /// 调用 Windows 原生 COM `IDesktopWallpaper` 设置全屏壁纸。
    pub fn set_native_wallpaper(path: &Path) -> Result<(), String> {
        Self::set_native_wallpaper_on(path, None)
    }

    pub fn set_native_wallpaper_on(path: &Path, monitor: Option<&str>) -> Result<(), String> {
        let monitor = monitor.map(HSTRING::from);
        let monitor = monitor
            .as_ref()
            .map_or(PCWSTR::null(), |id| PCWSTR(id.as_ptr()));
        let abs = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let clean = strip_verbatim_prefix(&abs.to_string_lossy()).to_string();
        let wide_path = HSTRING::from(clean);

        unsafe {
            let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let result = (|| {
                let desktop: IDesktopWallpaper =
                    CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL)
                        .map_err(|e| format!("创建 IDesktopWallpaper 失败: {e}"))?;
                desktop
                    .SetWallpaper(monitor, PCWSTR(wide_path.as_ptr()))
                    .map_err(|e| format!("SetWallpaper 失败: {e}"))
            })();
            if initialized {
                CoUninitialize();
            }
            result
        }
    }

    pub fn current_native_luma() -> Option<f32> {
        let mut path = [0u16; 260];
        unsafe {
            SystemParametersInfoW(
                SPI_GETDESKWALLPAPER,
                path.len() as u32,
                Some(path.as_mut_ptr().cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
            .ok()?;
        }
        let end = path.iter().position(|&character| character == 0)?;
        Self::sample_top_center_luma(Path::new(&String::from_utf16_lossy(&path[..end])))
    }

    pub fn island_thumbnail(path: &Path) -> Option<(u32, u32, Vec<u8>)> {
        let image = image::open(path).ok()?.thumbnail(284, 104).into_rgba8();
        let (width, height) = image.dimensions();
        let mut pixels = image.into_raw();
        for pixel in pixels.chunks_exact_mut(4) {
            let alpha = u16::from(pixel[3]);
            for channel in &mut pixel[..3] {
                *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
            }
            pixel.swap(0, 2);
        }
        Some((width, height, pixels))
    }

    /// 采样图片顶部中央区域（灵动岛所在位置）的平均相对亮度 `[0.0, 1.0]`。
    /// 亮度 `> LUMA_LIGHT_THRESHOLD` 时建议切为浅色岛。
    pub fn sample_top_center_luma(preview_path: &Path) -> Option<f32> {
        let img = image::open(preview_path).ok()?.to_rgb8();
        let (w, h) = img.dimensions();
        if w < 10 || h < 10 {
            return None;
        }

        let x_start = w / 3;
        let x_end = (w * 2) / 3;
        let y_end = (h / 10).max(4);

        let mut total_luma = 0.0_f64;
        let mut count = 0_u64;

        for y in (0..y_end).step_by(2) {
            for x in (x_start..x_end).step_by(2) {
                let p = img.get_pixel(x, y);
                let luma =
                    (0.2126 * p[0] as f64 + 0.7152 * p[1] as f64 + 0.0722 * p[2] as f64) / 255.0;
                total_luma += luma;
                count += 1;
            }
        }

        if count == 0 {
            None
        } else {
            Some((total_luma / count as f64) as f32)
        }
    }
}

fn strip_verbatim_prefix(path: &str) -> &str {
    path.strip_prefix(r"\\?\").unwrap_or(path)
}

fn infer_workshop_dir_from_exe(exe: &Path) -> Option<PathBuf> {
    // e.g. <steamapps>\common\wallpaper_engine\wallpaper64.exe
    let steamapps = exe.parent()?.parent()?.parent()?;
    Some(steamapps.join("workshop").join("content").join("431960"))
}

struct OwnedHandle(HANDLE);
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

fn find_wallpaper_engine_exe() -> Option<PathBuf> {
    let snapshot = OwnedHandle(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()? });
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };

    if unsafe { Process32FirstW(snapshot.0, &mut entry) }.is_err() {
        return None;
    }

    loop {
        let len = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
        if name.eq_ignore_ascii_case("wallpaper64.exe")
            || name.eq_ignore_ascii_case("wallpaper32.exe")
        {
            if let Some(path) = query_process_exe(entry.th32ProcessID) {
                return Some(path);
            }
        }
        if unsafe { Process32NextW(snapshot.0, &mut entry) }.is_err() {
            break;
        }
    }
    None
}

fn query_process_exe(pid: u32) -> Option<PathBuf> {
    let process =
        OwnedHandle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()? });
    let mut buf = vec![0u16; (MAX_PATH as usize) * 4];
    let mut len = buf.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_FORMAT(0),
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .ok()?;
    }
    if len == 0 {
        return None;
    }
    Some(PathBuf::from(String::from_utf16_lossy(
        &buf[..len as usize],
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_includes_entries_past_36_and_projects_without_previews() {
        let directory = std::env::temp_dir().join(format!(
            "aether-wallpaper-scan-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&directory).unwrap();
        let workshop = directory.join("workshop");
        let builtins = directory.join("projects/defaultprojects");
        for index in 0..40 {
            let project = workshop.join(format!("{index:02}"));
            fs::create_dir_all(&project).unwrap();
            fs::write(project.join("project.json"), r#"{"title":"Workshop"}"#).unwrap();
            fs::write(directory.join(format!("{index:02}.jpg")), []).unwrap();
        }
        let builtin = builtins.join("00");
        fs::create_dir_all(&builtin).unwrap();
        fs::write(builtin.join("project.json"), r#"{"title":"Built-in"}"#).unwrap();

        let mut manager = WallpaperManager {
            we_exe_path: Some(directory.join("wallpaper64.exe")),
            we_workshop_dir: Some(workshop),
            native_dir: Some(directory.clone()),
            include_we_builtins: false,
        };
        let dynamic_user_only = manager.list_wallpapers();
        manager.set_include_we_builtins(true);
        let dynamic_with_builtins = manager.list_wallpapers();
        manager.we_exe_path = None;
        let native = manager.list_wallpapers();
        fs::remove_dir_all(directory).unwrap();

        assert_eq!(dynamic_user_only.len(), 40);
        assert!(dynamic_user_only.iter().any(|entry| entry.id == "39"));
        assert!(!dynamic_user_only.iter().any(|entry| entry.id == "builtin:00"));
        assert_eq!(dynamic_with_builtins.len(), 41);
        assert!(dynamic_with_builtins.iter().any(|entry| entry.id == "builtin:00"));
        assert_eq!(native.len(), 40);
    }

    #[test]
    fn strips_windows_verbatim_prefix() {
        assert_eq!(
            strip_verbatim_prefix(r"\\?\C:\Users\Public\Pictures\demo.jpg"),
            r"C:\Users\Public\Pictures\demo.jpg"
        );
        assert_eq!(
            strip_verbatim_prefix(r"C:\Users\Public\Pictures\demo.jpg"),
            r"C:\Users\Public\Pictures\demo.jpg"
        );
    }

    #[test]
    fn infers_workshop_dir_from_we_exe() {
        let exe = Path::new(r"D:\SteamLibrary\steamapps\common\wallpaper_engine\wallpaper64.exe");
        assert_eq!(
            infer_workshop_dir_from_exe(exe),
            Some(PathBuf::from(
                r"D:\SteamLibrary\steamapps\workshop\content\431960"
            ))
        );
    }
}
