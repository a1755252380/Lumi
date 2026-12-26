//! 桌面联动 Dock 后台监听、文件过滤、基线/忽略状态持久化与安全回收站操作。
//!
//! 所有目录扫描与 `notify` 监听均在后台工作线程执行，完成后通过 `PostMessageW` 唤醒宿主消息循环，
//! 绝不在 UI 线程执行阻塞磁盘 IO。

use std::{
    collections::{BTreeSet, HashSet},
    fs, io,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{self, RecvTimeoutError},
    },
    thread::{self, JoinHandle},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use lumi_core::config::{
    AppConfig, DockDesktopSyncConfig, DockDesktopSyncMode, DockItemConfig, DockWidgetKind,
};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM},
    System::Com::CoTaskMemFree,
    UI::{
        Shell::{
            FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_SILENT, FOLDERID_Desktop,
            FOLDERID_PublicDesktop, KF_FLAG_DEFAULT, SHFILEOPSTRUCTW, SHFileOperationW,
            SHGetKnownFolderPath,
        },
        WindowsAndMessaging::{PostMessageW, WM_APP},
    },
};

/// 后台桌面扫描完成后通知宿主消息循环的自定义消息。
pub(crate) const DESKTOP_SYNC_READY: u32 = WM_APP + 138;

/// 文件系统事件去抖窗口，合并安装器多步写入或浏览器下载重命名抖动。
const DEBOUNCE_WINDOW: Duration = Duration::from_millis(300);

/// 单个有效桌面条目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DesktopEntry {
    pub path: PathBuf,
    pub key: String,
    pub modified: SystemTime,
    pub is_public: bool,
}

/// 一次完整的桌面目录扫描快照。
#[derive(Debug, Clone, Default)]
pub(crate) struct DesktopSnapshot {
    pub user_desktop: Option<PathBuf>,
    pub entries: Vec<DesktopEntry>,
}

/// 单个桌面联动 Dock 栏的持久化状态（独立于 `config/docks/<id>.toml`）。
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct DesktopSyncState {
    /// 启用收件箱模式时记录的基线路径集合（小写规范化路径）
    pub baseline: BTreeSet<String>,
    /// 用户在 Dock 上显式隐藏/忽略的路径集合（小写规范化路径）
    pub ignored: BTreeSet<String>,
}

/// Windows 路径大小写不敏感，统一转为小写规范化键便于去重和比对。
pub(crate) fn normalize_path_key(path: &Path) -> String {
    path.to_string_lossy().trim().to_ascii_lowercase()
}

/// 判断桌面条目是否应被展示：过滤 `desktop.ini`、隐藏/系统文件及常见临时未完成文件。
pub(crate) fn is_visible_desktop_entry(name: &str, file_attributes: u32) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.eq_ignore_ascii_case("desktop.ini") || trimmed.starts_with("~$") {
        return false;
    }
    let hidden_or_system = FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0;
    if file_attributes & hidden_or_system != 0 {
        return false;
    }
    if let Some(ext) = Path::new(trimmed).extension().and_then(|e| e.to_str()) {
        let lower = ext.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "tmp" | "crdownload" | "part" | "partial" | "download"
        ) {
            return false;
        }
    }
    true
}

/// 解析 Windows 当前用户桌面与公共桌面目录。
pub(crate) fn desktop_directories() -> (Option<PathBuf>, Option<PathBuf>) {
    let user = known_folder_path(&FOLDERID_Desktop)
        .or_else(|| std::env::var_os("USERPROFILE").map(|root| PathBuf::from(root).join("Desktop")));
    let public = known_folder_path(&FOLDERID_PublicDesktop)
        .or_else(|| std::env::var_os("PUBLIC").map(|root| PathBuf::from(root).join("Desktop")));
    (user, public)
}

fn known_folder_path(folder_id: &windows::core::GUID) -> Option<PathBuf> {
    // SAFETY: SHGetKnownFolderPath 返回由 COM 分配的宽字符串，随后立即通过 CoTaskMemFree 释放。
    unsafe {
        let raw = SHGetKnownFolderPath(folder_id, KF_FLAG_DEFAULT, None).ok()?;
        let text = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0 as *const _));
        text.filter(|s| !s.trim().is_empty()).map(PathBuf::from)
    }
}

/// 扫描用户桌面与可选公共桌面目录，忽略不存在或无权限的目录，按修改时间倒序排列。
pub(crate) fn scan_directories(
    user_desktop: Option<&Path>,
    public_desktop: Option<&Path>,
) -> DesktopSnapshot {
    let mut entries = Vec::new();
    let mut seen = HashSet::new();

    if let Some(dir) = user_desktop {
        collect_dir_entries(dir, false, &mut seen, &mut entries);
    }
    if let Some(dir) = public_desktop {
        let same_as_user = user_desktop.is_some_and(|u| normalize_path_key(u) == normalize_path_key(dir));
        if !same_as_user {
            collect_dir_entries(dir, true, &mut seen, &mut entries);
        }
    }

    entries.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| a.key.cmp(&b.key))
    });

    DesktopSnapshot {
        user_desktop: user_desktop.map(Path::to_path_buf),
        entries,
    }
}

fn collect_dir_entries(
    dir: &Path,
    is_public: bool,
    seen: &mut HashSet<String>,
    out: &mut Vec<DesktopEntry>,
) {
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };
    for entry in read_dir.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !is_visible_desktop_entry(name_str, meta.file_attributes()) {
            continue;
        }
        let path = entry.path();
        let key = normalize_path_key(&path);
        if !seen.insert(key.clone()) {
            continue;
        }
        let modified = meta
            .modified()
            .or_else(|_| meta.created())
            .unwrap_or(UNIX_EPOCH);
        out.push(DesktopEntry {
            path,
            key,
            modified,
            is_public,
        });
    }
}

/// 根据配置模式、基线与忽略列表生成当前应渲染的动态 Dock 项（超出上限时末尾附带 FolderStack）。
pub(crate) fn resolve_synced_items(
    snapshot: &DesktopSnapshot,
    cfg: &DockDesktopSyncConfig,
    state: &DesktopSyncState,
) -> Vec<DockItemConfig> {
    if !cfg.enabled {
        return Vec::new();
    }
    let matching: Vec<&DesktopEntry> = snapshot
        .entries
        .iter()
        .filter(|entry| {
            if entry.is_public && !cfg.include_public_desktop {
                return false;
            }
            if state.ignored.contains(&entry.key) {
                return false;
            }
            match cfg.mode {
                DockDesktopSyncMode::Inbox => !state.baseline.contains(&entry.key),
                DockDesktopSyncMode::Mirror => true,
            }
        })
        .collect();

    let limit = (cfg.max_items as usize).clamp(1, 24);
    let overflowed = matching.len() > limit;
    let mut items: Vec<DockItemConfig> = matching
        .into_iter()
        .take(limit)
        .map(|entry| DockItemConfig::App {
            target: entry.path.to_string_lossy().into_owned(),
            label: String::new(),
        })
        .collect();

    if overflowed {
        items.push(DockItemConfig::Widget {
            kind: DockWidgetKind::FolderStack,
            path: snapshot
                .user_desktop
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned()),
        });
    }
    items
}

/// 读取已有状态文件；若不存在，则以当前桌面快照作为初始基线并原子落盘。
pub(crate) fn load_or_init_state(
    state_path: &Path,
    snapshot: &DesktopSnapshot,
) -> DesktopSyncState {
    if let Ok(contents) = fs::read_to_string(state_path)
        && let Ok(parsed) = serde_json::from_str::<DesktopSyncState>(&contents)
    {
        return parsed;
    }
    let state = DesktopSyncState {
        baseline: snapshot.entries.iter().map(|e| e.key.clone()).collect(),
        ignored: BTreeSet::new(),
    };
    let _ = save_state(state_path, &state);
    state
}

/// 原子写入基线快照与忽略列表。
pub(crate) fn save_state(state_path: &Path, state: &DesktopSyncState) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(state)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    AppConfig::atomic_write(state_path, &bytes)
}

/// 安全将桌面文件或快捷方式移入 Windows 回收站（可恢复），仅在用户显式点击「移入回收站」时调用。
pub(crate) fn move_to_recycle_bin(target: &str) -> bool {
    let trimmed = target.trim();
    if trimmed.is_empty() || !Path::new(trimmed).exists() {
        return false;
    }
    let mut wide: Vec<u16> = trimmed.encode_utf16().collect();
    // SHFileOperationW 的 pFrom 要求双 NUL 结尾。
    wide.push(0);
    wide.push(0);

    let mut op = SHFILEOPSTRUCTW {
        hwnd: HWND::default(),
        wFunc: FO_DELETE,
        pFrom: windows::core::PCWSTR(wide.as_ptr()),
        pTo: windows::core::PCWSTR::null(),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT).0 as u16,
        fAnyOperationsAborted: false.into(),
        hNameMappings: std::ptr::null_mut(),
        lpszProgressTitle: windows::core::PCWSTR::null(),
    };
    // SAFETY: wide 为有效的双 NUL 结尾宽字符串且在调用期间保持存活。
    let status = unsafe { SHFileOperationW(&mut op) };
    status == 0 && !op.fAnyOperationsAborted.as_bool()
}

enum WatcherCommand {
    FsChanged,
    RefreshNow,
    Stop,
}

/// 按需运行的后台桌面目录监听服务；Drop 时自动停止线程并释放系统目录句柄。
pub(crate) struct DesktopWatcher {
    tx: mpsc::Sender<WatcherCommand>,
    latest: Arc<Mutex<Option<DesktopSnapshot>>>,
    handle: Option<JoinHandle<()>>,
}

impl DesktopWatcher {
    pub(crate) fn start(host: HWND, include_public: bool) -> Self {
        let (tx, rx) = mpsc::channel();
        let latest = Arc::new(Mutex::new(None));
        let latest_worker = Arc::clone(&latest);
        let notify_tx = tx.clone();
        let host_raw = host.0 as usize;

        let handle = thread::Builder::new()
            .name("dock-desktop-sync".into())
            .spawn(move || {
                let (user_dir, public_dir) = desktop_directories();
                let watched_public = include_public.then_some(public_dir).flatten();

                let publish = || {
                    let snapshot = scan_directories(user_dir.as_deref(), watched_public.as_deref());
                    if let Ok(mut guard) = latest_worker.lock() {
                        *guard = Some(snapshot);
                    }
                    // SAFETY: 仅发送自定义无指针唤醒消息，宿主销毁后 PostMessageW 自动忽略。
                    unsafe {
                        let _ = PostMessageW(
                            HWND(host_raw as *mut _),
                            DESKTOP_SYNC_READY,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                };

                // 启动后先执行一次基线/首屏扫描。
                publish();

                let mut watcher: Option<RecommendedWatcher> =
                    notify::recommended_watcher(move |result: notify::Result<Event>| {
                        if result.is_ok() {
                            let _ = notify_tx.send(WatcherCommand::FsChanged);
                        }
                    })
                    .ok();

                if let Some(w) = watcher.as_mut() {
                    if let Some(dir) = user_dir.as_deref().filter(|p| p.is_dir()) {
                        let _ = w.watch(dir, RecursiveMode::NonRecursive);
                    }
                    if let Some(dir) = watched_public.as_deref().filter(|p| p.is_dir()) {
                        let same = user_dir
                            .as_deref()
                            .is_some_and(|u| normalize_path_key(u) == normalize_path_key(dir));
                        if !same {
                            let _ = w.watch(dir, RecursiveMode::NonRecursive);
                        }
                    }
                }

                let mut pending = false;
                loop {
                    let msg = if pending {
                        rx.recv_timeout(DEBOUNCE_WINDOW)
                    } else {
                        rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
                    };
                    match msg {
                        Ok(WatcherCommand::FsChanged) => {
                            pending = true;
                        }
                        Ok(WatcherCommand::RefreshNow) => {
                            pending = false;
                            publish();
                        }
                        Ok(WatcherCommand::Stop) | Err(RecvTimeoutError::Disconnected) => {
                            break;
                        }
                        Err(RecvTimeoutError::Timeout) => {
                            if pending {
                                pending = false;
                                publish();
                            }
                        }
                    }
                }
                drop(watcher);
            })
            .ok();

        Self {
            tx,
            latest,
            handle,
        }
    }

    pub(crate) fn trigger_refresh(&self) {
        let _ = self.tx.send(WatcherCommand::RefreshNow);
    }

    pub(crate) fn latest_snapshot(&self) -> Option<DesktopSnapshot> {
        self.latest.lock().ok().and_then(|guard| guard.clone())
    }
}

impl Drop for DesktopWatcher {
    fn drop(&mut self) {
        let _ = self.tx.send(WatcherCommand::Stop);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_entry(dir: &Path, name: &str, secs: u64, is_public: bool) -> DesktopEntry {
        let path = dir.join(name);
        DesktopEntry {
            key: normalize_path_key(&path),
            path,
            modified: UNIX_EPOCH + Duration::from_secs(secs),
            is_public,
        }
    }

    #[test]
    fn filters_system_hidden_and_temp_files() {
        assert!(!is_visible_desktop_entry("desktop.ini", 0));
        assert!(!is_visible_desktop_entry("DESKTOP.INI", 0));
        assert!(!is_visible_desktop_entry("~$report.docx", 0));
        assert!(!is_visible_desktop_entry("installer.crdownload", 0));
        assert!(!is_visible_desktop_entry("draft.tmp", 0));
        assert!(!is_visible_desktop_entry("archive.part", 0));
        assert!(!is_visible_desktop_entry("secret.lnk", FILE_ATTRIBUTE_HIDDEN.0));
        assert!(!is_visible_desktop_entry("sys.lnk", FILE_ATTRIBUTE_SYSTEM.0));

        assert!(is_visible_desktop_entry("Steam.lnk", 0));
        assert!(is_visible_desktop_entry("Notes.txt", 0));
        assert!(is_visible_desktop_entry("ProjectFolder", 0));
    }

    #[test]
    fn inbox_mode_shows_only_new_entries_and_respects_ignored() {
        let user_dir = PathBuf::from(r"C:\Users\Demo\Desktop");
        let old_entry = make_entry(&user_dir, "Old.lnk", 100, false);
        let new_a = make_entry(&user_dir, "NewA.lnk", 200, false);
        let new_b = make_entry(&user_dir, "Installer.exe", 300, false);

        let snapshot = DesktopSnapshot {
            user_desktop: Some(user_dir.clone()),
            entries: vec![new_b.clone(), new_a.clone(), old_entry.clone()],
        };
        let cfg = DockDesktopSyncConfig {
            enabled: true,
            mode: DockDesktopSyncMode::Inbox,
            include_public_desktop: true,
            max_items: 16,
        };
        let mut state = DesktopSyncState::default();
        state.baseline.insert(old_entry.key.clone());

        let items = resolve_synced_items(&snapshot, &cfg, &state);
        assert_eq!(items.len(), 2);
        assert!(matches!(&items[0], DockItemConfig::App { target, .. } if target.ends_with("Installer.exe")));
        assert!(matches!(&items[1], DockItemConfig::App { target, .. } if target.ends_with("NewA.lnk")));

        // 忽略其中一项后不再显示
        state.ignored.insert(new_b.key.clone());
        let after_hide = resolve_synced_items(&snapshot, &cfg, &state);
        assert_eq!(after_hide.len(), 1);
        assert!(matches!(&after_hide[0], DockItemConfig::App { target, .. } if target.ends_with("NewA.lnk")));
    }

    #[test]
    fn mirror_mode_shows_all_non_ignored_entries() {
        let user_dir = PathBuf::from(r"C:\Users\Demo\Desktop");
        let public_dir = PathBuf::from(r"C:\Users\Public\Desktop");
        let user_item = make_entry(&user_dir, "Notes.txt", 100, false);
        let public_item = make_entry(&public_dir, "App.lnk", 200, true);
        let snapshot = DesktopSnapshot {
            user_desktop: Some(user_dir),
            entries: vec![public_item.clone(), user_item.clone()],
        };
        let mut state = DesktopSyncState::default();
        state.baseline.insert(user_item.key.clone());

        let cfg = DockDesktopSyncConfig {
            enabled: true,
            mode: DockDesktopSyncMode::Mirror,
            include_public_desktop: true,
            max_items: 16,
        };
        let items = resolve_synced_items(&snapshot, &cfg, &state);
        assert_eq!(items.len(), 2);

        let user_only = DockDesktopSyncConfig {
            include_public_desktop: false,
            ..cfg
        };
        let items_user_only = resolve_synced_items(&snapshot, &user_only, &state);
        assert_eq!(items_user_only.len(), 1);
        assert!(matches!(&items_user_only[0], DockItemConfig::App { target, .. } if target.ends_with("Notes.txt")));
    }

    #[test]
    fn overflow_appends_folder_stack_widget() {
        let user_dir = PathBuf::from(r"C:\Users\Demo\Desktop");
        let entries: Vec<DesktopEntry> = (0..50)
            .map(|idx| make_entry(&user_dir, &format!("file-{idx:02}.txt"), 1000 - idx as u64, false))
            .collect();
        let snapshot = DesktopSnapshot {
            user_desktop: Some(user_dir.clone()),
            entries,
        };
        let cfg = DockDesktopSyncConfig {
            enabled: true,
            mode: DockDesktopSyncMode::Mirror,
            include_public_desktop: true,
            max_items: 16,
        };
        let items = resolve_synced_items(&snapshot, &cfg, &DesktopSyncState::default());
        assert_eq!(items.len(), 17);
        assert!(matches!(
            items.last(),
            Some(DockItemConfig::Widget {
                kind: DockWidgetKind::FolderStack,
                path: Some(p),
            }) if p == &user_dir.to_string_lossy()
        ));
    }

    #[test]
    fn gracefully_skips_missing_public_desktop_and_persists_baseline() {
        let root = std::env::temp_dir().join(format!(
            "lumi-dock-desktop-sync-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let user_dir = root.join("Desktop");
        let missing_public = root.join("MissingPublicDesktop");
        fs::create_dir_all(&user_dir).unwrap();
        fs::write(user_dir.join("Keep.lnk"), b"shortcut").unwrap();
        fs::write(user_dir.join("desktop.ini"), b"hidden").unwrap();
        fs::write(user_dir.join("downloading.crdownload"), b"tmp").unwrap();

        let snapshot = scan_directories(Some(&user_dir), Some(&missing_public));
        assert_eq!(snapshot.entries.len(), 1);
        assert!(snapshot.entries[0].path.ends_with("Keep.lnk"));

        let state_path = root.join("cache").join("desktop-sync.json");
        let state = load_or_init_state(&state_path, &snapshot);
        assert_eq!(state.baseline.len(), 1);
        assert!(state_path.is_file());

        // 模拟下载完成重命名：从 .crdownload 变为 .exe 后再次扫描应出现在 Inbox 中
        fs::rename(
            user_dir.join("downloading.crdownload"),
            user_dir.join("Setup.exe"),
        )
        .unwrap();
        let next_snapshot = scan_directories(Some(&user_dir), Some(&missing_public));
        let cfg = DockDesktopSyncConfig {
            enabled: true,
            mode: DockDesktopSyncMode::Inbox,
            include_public_desktop: true,
            max_items: 16,
        };
        let items = resolve_synced_items(&next_snapshot, &cfg, &state);
        assert_eq!(items.len(), 1);
        assert!(matches!(&items[0], DockItemConfig::App { target, .. } if target.ends_with("Setup.exe")));

        let _ = fs::remove_dir_all(&root);
    }
}
