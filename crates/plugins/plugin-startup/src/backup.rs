use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use chrono::Local;
use serde::{Deserialize, Serialize};

use crate::config::{EntrySource, QueueItem, StartupQueueFile};
use sha2::{Digest, Sha256};

const MAX_HISTORY_BACKUPS: usize = 10;

/// 单份开机项备份快照
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupSnapshot {
    pub version: u32,
    #[serde(default)]
    pub scene: u8,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub checksum: String,
    pub created_at: String,
    pub reason: String,
    pub items: Vec<QueueItem>,
}

impl BackupSnapshot {
    // 摘要用于检测文件损坏，不是来源认证。
    pub fn digest(&self) -> io::Result<String> {
        let data = serde_json::to_vec(&(
            self.version,
            &self.created_at,
            &self.reason,
            self.scene,
            &self.items,
        ))?;
        Ok(format!("{:x}", Sha256::digest(data)))
    }
}
pub fn read_checked(path: &Path) -> io::Result<BackupSnapshot> {
    use std::io::Read;
    let mut bytes = vec![];
    const LIMIT: u64 = 8 * 1024 * 1024;
    fs::File::open(path)?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(io::Error::other("快照超过 8 MiB"));
    }
    let snap: BackupSnapshot = serde_json::from_slice(&bytes)?;
    match snap.version {
        1 if snap.checksum.is_empty() => {}
        2 if snap.checksum == snap.digest()? => {}
        _ => return Err(io::Error::other("备份版本未知或校验失败")),
    }
    StartupQueueFile {
        scene: snap.scene,
        items: snap.items.clone(),
    }
    .validate()?;
    Ok(snap)
}
/// 外部备份只携带场景和调度策略，不导出命令行、路径或原始注册表内容。
pub fn portable(q: &StartupQueueFile) -> io::Result<BackupSnapshot> {
    q.validate()?;
    let mut snap = BackupSnapshot {
        version: 2,
        scene: q.scene,
        created_at: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        reason: "导出的启动计划".into(),
        items: q.items.clone(),
        checksum: String::new(),
    };
    for i in &mut snap.items {
        i.command.clear();
        i.args.clear();
        i.original = None;
    }
    snap.checksum = snap.digest()?;
    Ok(snap)
}
/// 在后台线程使用系统文件对话框，取消不会写入文件。
pub fn choose_file(save: bool) -> io::Result<Option<PathBuf>> {
    pick(save, "Lumi JSON\0*.json\0\0")
}
pub fn pick(save: bool, pattern: &str) -> io::Result<Option<PathBuf>> {
    use std::os::windows::ffi::OsStringExt;
    use windows::{
        core::{w, PCWSTR, PWSTR},
        Win32::UI::Controls::Dialogs::*,
    };
    let mut buf = vec![0u16; 32768];
    if save {
        let name = format!("Lumi-{}.json", Local::now().format("%Y%m%d-%H%M%S"));
        for (dst, src) in buf.iter_mut().zip(name.encode_utf16()) {
            *dst = src
        }
    }
    let filter: Vec<u16> = pattern.encode_utf16().collect();
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrDefExt: if save { w!("json") } else { PCWSTR::null() },
        Flags: OFN_NOCHANGEDIR
            | OFN_PATHMUSTEXIST
            | OFN_EXPLORER
            | if save {
                OFN_OVERWRITEPROMPT
            } else {
                // 保留快捷方式本身，从而保留其参数、起始目录与窗口设置。
                OFN_FILEMUSTEXIST
                    | if pattern.contains("*.lnk") {
                        OFN_NODEREFERENCELINKS
                    } else {
                        Default::default()
                    }
            },
        ..Default::default()
    };
    // SAFETY: 文件名和双零结尾的筛选器在同步调用期间保持有效。
    unsafe {
        let ok = if save {
            GetSaveFileNameW(&mut dialog)
        } else {
            GetOpenFileNameW(&mut dialog)
        };
        if !ok.as_bool() {
            if CommDlgExtendedError().0 == 0 {
                return Ok(None);
            }
            return Err(io::Error::other("无法打开文件选择器"));
        }
    }
    let n = buf
        .iter()
        .position(|c| *c == 0)
        .ok_or_else(|| io::Error::other("路径过长"))?;
    let path = PathBuf::from(std::ffi::OsString::from_wide(&buf[..n]));
    if !pattern.starts_with("Lumi JSON") {
        return Ok(Some(path));
    }
    if !path
        .extension()
        .is_some_and(|v| v.eq_ignore_ascii_case("json"))
    {
        return Err(io::Error::other("请选择 JSON 文件"));
    }
    if save
        && path
            .parent()
            .ok_or_else(|| io::Error::other("无效路径"))?
            .canonicalize()?
            .starts_with(lumi_sdk::storage::data_dir()?.canonicalize()?)
    {
        return Err(io::Error::other("请导出到插件目录之外"));
    }
    Ok(Some(path))
}
pub fn catalog() -> io::Result<Vec<PathBuf>> {
    let dir = backup_dir()?;
    let mut paths = vec![];
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let text = name.to_string_lossy();
        if entry.file_type()?.is_file()
            && text.starts_with("startup_backup_")
            && text.ends_with(".json")
        {
            paths.push(entry.path())
        }
    }
    paths.sort_by(|a, b| b.cmp(a));
    paths.truncate(MAX_HISTORY_BACKUPS);
    let latest = dir.join("latest_backup.json");
    if latest.try_exists()?
        && !paths
            .first()
            .is_some_and(|p| fs::read(p).ok() == fs::read(&latest).ok())
    {
        paths.insert(0, latest)
    }
    Ok(paths)
}
/// 仅匹配仍存在的同源项目，禁止从快照引入新的命令和注册表目标。
pub fn plan(current: &StartupQueueFile, snap: &BackupSnapshot) -> io::Result<StartupQueueFile> {
    let mut remaining = current.items.clone();
    let mut items = Vec::new();
    for saved in &snap.items {
        if let Some(k) = remaining.iter().position(|i| {
            i.id == saved.id
                && i.source == saved.source
                && i.reg_name.eq_ignore_ascii_case(&saved.reg_name)
        }) {
            let mut i = remaining.remove(k);
            i.stage = saved.stage;
            i.excluded = saved.excluded;
            i.condition = saved.condition;
            i.rules = saved.rules.clone();
            i.delay_secs = saved.delay_secs;
            i.launch_minimized = saved.launch_minimized;
            i.managed = saved.managed;
            items.push(i);
        } else if saved.source == EntrySource::Manual && saved.managed {
            return Err(io::Error::other(format!(
                "请先手动添加 {} 再恢复",
                saved.display_name
            )));
        } else if saved.managed {
            return Err(io::Error::other(format!(
                "未找到原启动项：{}",
                saved.display_name
            )));
        }
    }
    for i in &mut remaining {
        i.managed = false
    }
    items.append(&mut remaining);
    let next = StartupQueueFile {
        items,
        scene: snap.scene,
    };
    next.validate()?;
    Ok(next)
}
/// 自检结果报告（防止路径失效或配置损坏导致开机卡住）
#[derive(Debug, Clone)]
pub struct SelfCheckReport {
    pub total_managed: usize,
    pub missing_executables: Vec<String>,
    pub backup_ready: bool,
    pub latest_backup_time: Option<String>,
}

impl SelfCheckReport {
    pub fn summary(&self) -> String {
        if !self.backup_ready {
            return "最新快照校验失败或备份目录不可用，请检查备份历史。".into();
        }
        let backup_str = self.latest_backup_time.as_deref().unwrap_or("暂无备份");
        if self.missing_executables.is_empty() {
            format!(
                "自检通过：已接管 {} 项均有效 · 最近备份：{}",
                self.total_managed, backup_str
            )
        } else {
            format!(
                "发现 {} 项路径失效（{}）· 最近备份：{}",
                self.missing_executables.len(),
                self.missing_executables.join(", "),
                backup_str
            )
        }
    }
}

pub fn backup_dir() -> io::Result<PathBuf> {
    let dir = lumi_sdk::storage::data_dir()?.join("backups");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// 创建 JSON 历史快照 + 更新 latest_backup.json + 生成脱离 Lumi 可双击救砖的 emergency_restore.reg
pub fn create_backup(queue: &StartupQueueFile, reason: &str) -> io::Result<BackupSnapshot> {
    let dir = backup_dir()?;
    create_backup_in_dir(&dir, queue, reason)
}

pub fn create_backup_in_dir(
    dir: &Path,
    queue: &StartupQueueFile,
    reason: &str,
) -> io::Result<BackupSnapshot> {
    fs::create_dir_all(dir)?;
    let now = Local::now();
    queue.validate()?;
    let items = &queue.items;
    let mut snapshot = BackupSnapshot {
        scene: queue.scene,
        checksum: String::new(),
        version: 2,
        created_at: now.format("%Y-%m-%d %H:%M:%S").to_string(),
        reason: reason.to_string(),
        items: items.to_vec(),
    };

    snapshot.checksum = snapshot.digest()?;
    let json = serde_json::to_string_pretty(&snapshot).map_err(io::Error::other)?;
    if json.len() > 8 * 1024 * 1024 {
        return Err(io::Error::other("快照超过 8 MiB"));
    }

    // 1. 写入带时间戳的历史快照
    let ts_name = format!("startup_backup_{}.json", now.format("%Y%m%d_%H%M%S_%f"));
    lumi_sdk::storage::atomic_write(&dir.join(&ts_name), json.as_bytes())?;

    read_checked(&dir.join(&ts_name))?;
    // 2. 更新最新快照指针
    lumi_sdk::storage::atomic_write(&dir.join("latest_backup.json"), json.as_bytes())?;

    // 3. 同步导出 Windows 原生紧急还原 .reg 脚本（即使 Lumi 无法启动也能双击一键恢复）
    let reg_script = generate_emergency_reg_script(items);
    lumi_sdk::storage::atomic_write(&dir.join("emergency_restore.reg"), &reg_bytes(&reg_script))?;

    // 4. 清理超过上限的历史快照
    prune_old_backups(dir, MAX_HISTORY_BACKUPS);

    Ok(snapshot)
}

/// 读取最近一份备份快照
pub fn load_latest_backup() -> io::Result<BackupSnapshot> {
    let dir = backup_dir()?;
    load_latest_backup_in_dir(&dir)
}

pub fn load_latest_backup_in_dir(dir: &Path) -> io::Result<BackupSnapshot> {
    read_checked(&dir.join("latest_backup.json"))
}

/// 执行健康自检：验证已接管项的可执行路径是否存在、备份目录是否正常
pub fn run_self_check(items: &[QueueItem]) -> SelfCheckReport {
    let mut missing = Vec::new();
    let managed_items: Vec<&QueueItem> = items.iter().filter(|i| i.managed).collect();

    for item in &managed_items {
        let p = Path::new(&item.command);
        if item.command.trim().is_empty() || !p.exists() {
            missing.push(item.display_name.clone());
        }
    }

    let (backup_ready, latest_time) = match load_latest_backup() {
        Ok(snap) => (true, Some(snap.created_at)),
        Err(e) => (
            e.kind() == io::ErrorKind::NotFound && backup_dir().is_ok(),
            None,
        ),
    };

    SelfCheckReport {
        total_managed: managed_items.len(),
        missing_executables: missing,
        backup_ready,
        latest_backup_time: latest_time,
    }
}

/// 生成标准 Windows Registry Editor 5.00 格式的紧急还原脚本
/// 仅包含被接管项的原始 StartupApproved 状态（02 = 启用，03 = 禁用）
pub fn reg_bytes(script: &str) -> Vec<u8> {
    std::iter::once(0xfeffu16)
        .chain(script.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect()
}
pub fn generate_emergency_reg_script(items: &[QueueItem]) -> String {
    let mut out = String::from("Windows Registry Editor Version 5.00\r\n");
    out.push_str("; Lumi plugin-startup 紧急还原脚本\r\n");
    out.push_str("; 双击导入即可将所有由 Lumi 接管的开机项恢复为原始 Windows 启动状态\r\n\r\n");

    let groups = [
        (
            EntrySource::HkcuRun,
            r"[HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run]",
        ),
        (
            EntrySource::HklmRun,
            r"[HKEY_LOCAL_MACHINE\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run]",
        ),
        (
            EntrySource::StartupFolder,
            r"[HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder]",
        ),
    ];

    for (source, header) in groups {
        let matched: Vec<&QueueItem> = items
            .iter()
            .filter(|i| i.source == source && i.managed)
            .collect();
        if matched.is_empty() {
            continue;
        }
        out.push_str(header);
        out.push_str("\r\n");
        for item in matched {
            let escaped = item.reg_name.replace('\\', "\\\\").replace('"', "\\\"");
            if let Some(raw) = &item.original {
                let value = if raw.is_empty() {
                    "-".into()
                } else {
                    format!(
                        "hex:{}",
                        raw.iter()
                            .map(|v| format!("{v:02x}"))
                            .collect::<Vec<_>>()
                            .join(",")
                    )
                };
                out.push_str(&format!("\"{escaped}\"={value}\r\n"));
                continue;
            }
            let first_byte = if item.was_system_enabled { "02" } else { "03" };
            out.push_str(&format!(
                "\"{escaped}\"=hex:{first_byte},00,00,00,00,00,00,00,00,00,00,00\r\n"
            ));
        }
        out.push_str("\r\n");
    }

    out
}

fn prune_old_backups(dir: &Path, keep: usize) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.starts_with("startup_backup_") && n.ends_with(".json"))
                .unwrap_or(false)
        })
        .collect();

    files.sort();
    if files.len() > keep {
        let remove_count = files.len() - keep;
        for old in files.into_iter().take(remove_count) {
            let _ = fs::remove_file(old);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{LaunchCondition, RiskTier};

    fn sample_item(name: &str, managed: bool, was_enabled: bool) -> QueueItem {
        QueueItem {
            id: format!("HkcuRun:{}", name.to_ascii_lowercase()),
            reg_name: name.to_string(),
            display_name: name.to_string(),
            publisher: "HKCU\\Run".to_string(),
            source: EntrySource::HkcuRun,
            tier: RiskTier::Application,
            command: format!("C:\\Apps\\{name}.exe"),
            args: vec![],
            delay_secs: 2,
            condition: LaunchCondition::FixedDelay,
            managed,
            missing: false,
            was_system_enabled: was_enabled,
            stage: 0,
            excluded: 0,
            original: None,
            launch_minimized: true,
            rules: Default::default(),
            probes: vec![],
        }
    }

    #[test]
    fn panel_groups_and_moves_only_visible_peers() {
        use crate::worker::{move_item, panel_queue, Edit};
        let mut q = StartupQueueFile {
            scene: 0,
            items: vec![
                sample_item("off", false, false),
                sample_item("first", true, false),
                sample_item("windows", false, true),
                sample_item("skip", true, true),
                sample_item("last", true, true),
            ],
        };
        q.items[3].excluded = 1;
        let names = |q: &StartupQueueFile| {
            panel_queue(q)
                .items
                .into_iter()
                .map(|i| i.reg_name)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&q), ["first", "last", "windows", "off", "skip"]);
        move_item(&mut q, 1, Edit::Move(1)).unwrap();
        assert_eq!(names(&q), ["last", "first", "windows", "off", "skip"]);
        assert!(move_item(&mut q, 4, Edit::Move(1)).is_err());
        move_item(&mut q, 4, Edit::MoveTo(0)).unwrap();
        q.scene = 1;
        assert_eq!(names(&q), ["first", "skip", "last", "windows", "off"]);
    }

    #[test]
    fn cleanup_rejects_ambiguous_or_protected_targets() {
        use crate::registry::{missing_run, remove_missing};
        let mut i = sample_item("LumiMissingTest", true, false);
        i.command = std::env::temp_dir()
            .join("LumiMissingTest-9009385.exe")
            .to_string_lossy()
            .into_owned();
        assert!(missing_run(&i));
        assert!(remove_missing(&i).is_err());
        i.managed = false;
        i.tier = RiskTier::ProtectedSystem;
        assert!(remove_missing(&i).is_err());
        for path in [
            r"\\server\share\a.exe",
            r"%APPDATA%\a.exe",
            "a.exe",
            r"C:\Program",
        ] {
            i.command = path.into();
            assert!(!missing_run(&i));
        }
        i.command = std::env::current_exe()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert!(!missing_run(&i));
    }

    #[test]
    fn portable_plan_preserves_live_command() {
        let mut i = sample_item("app", true, true);
        i.args = vec!["private".into()];
        i.original = Some(vec![2; 12]);
        i.excluded = 4;
        let current = StartupQueueFile {
            scene: 1,
            items: vec![i],
        };
        let mut snap = portable(&current).unwrap();
        let encoded = serde_json::to_string(&snap).unwrap();
        assert!(!encoded.contains("private"));
        assert!(snap.items[0].command.is_empty());
        assert!(snap.items[0].original.is_none());
        snap.items[0].command = "changed".into();
        snap.scene = 2;
        let next = plan(&current, &snap).unwrap();
        assert_eq!(next.items[0].command, current.items[0].command);
        assert_eq!(next.items[0].args, current.items[0].args);
        assert_eq!(current.selected().len(), 1);
        assert!(next.selected().is_empty());
        assert!(next.items[0].managed);
        snap.items[0].reg_name = "other".into();
        assert!(plan(&current, &snap).is_err());
    }
    #[test]
    fn verify_and_reject_corruption() {
        let path = std::env::temp_dir().join(format!("lumi-snapshot-{}.json", std::process::id()));
        let mut snap = portable(&StartupQueueFile {
            items: vec![sample_item("a", true, true)],
            scene: 1,
        })
        .unwrap();
        let write = |s: &BackupSnapshot| fs::write(&path, serde_json::to_vec(s).unwrap()).unwrap();
        write(&snap);
        read_checked(&path).unwrap();
        snap.scene = 3;
        write(&snap);
        assert!(read_checked(&path).is_err());
        snap.version = 1;
        snap.checksum.clear();
        write(&snap);
        read_checked(&path).unwrap();
        snap.items.push(snap.items[0].clone());
        write(&snap);
        assert!(read_checked(&path).is_err());
        snap.items.clear();
        snap.scene = 10;
        write(&snap);
        assert!(read_checked(&path).is_err());
        snap.scene = 0;
        snap.version = 99;
        write(&snap);
        assert!(read_checked(&path).is_err());
        fs::remove_file(path).unwrap();
    }
    #[test]
    fn backup_preview_detects_changes_and_retains_ten() {
        let tmp = std::env::temp_dir().join(format!("lumi-preview-{}", std::process::id()));
        fs::create_dir_all(&tmp).unwrap();
        lumi_sdk::storage::initialize(tmp.clone()).unwrap();
        let mut q = StartupQueueFile {
            scene: 1,
            items: vec![sample_item("unit", true, true)],
        };
        crate::config::save_queue(&q).unwrap();
        for n in 0..12 {
            create_backup(&q, &n.to_string()).unwrap();
        }
        let paths = catalog().unwrap();
        assert_eq!(paths.len(), 10);
        assert_eq!(read_checked(&paths[0]).unwrap().reason, "11");
        let (preview, _) = crate::worker::Preview::open(paths[1].clone()).unwrap();
        q.scene = 2;
        crate::config::save_queue(&q).unwrap();
        assert!(preview.confirm().is_err());
        let (preview, _) = crate::worker::Preview::open(paths[1].clone()).unwrap();
        fs::copy(&paths[2], &paths[1]).unwrap();
        assert!(preview.confirm().is_err());
        let (preview, _) = crate::worker::Preview::open(paths[0].clone()).unwrap();
        assert_eq!(preview.confirm().unwrap().scene, 1);
        // 使用未接管的测试项走完后台编辑、备份、预览及确认，不触碰系统启动项。
        use crate::{
            worker::{Edit, Request},
            UiCommand,
        };
        use std::sync::{mpsc, Arc, Mutex};
        q.items[0].managed = false;
        crate::config::save_queue(&q).unwrap();
        let (jobs, rx) = mpsc::channel();
        let (ui, events) = mpsc::channel();
        let worker =
            std::thread::spawn(move || crate::worker::run(rx, ui, Arc::new(Mutex::default())));
        let request = |op| {
            jobs.send(Request(op, String::new())).unwrap();
            events
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
        };
        assert!(matches!(request(Edit::Backup),UiCommand::Updated(_,_,msg) if msg=="已备份"));
        assert!(matches!(request(Edit::Scene(3)),UiCommand::Updated(q,_,_) if q.scene==3));
        let UiCommand::Detail(_, digest, _, _) = request(Edit::Browse(0)) else {
            panic!("预览响应错误")
        };
        assert!(!digest.is_empty());
        assert!(
            matches!(request(Edit::Confirm("stale".into())),UiCommand::Updated(q,_,msg) if q.scene==3&&msg.starts_with("操作失败"))
        );
        assert!(matches!(request(Edit::Confirm(digest)),UiCommand::Updated(q,_,_) if q.scene==2));
        assert_eq!(crate::config::load_queue().unwrap().scene, 2);
        assert_eq!(load_latest_backup().unwrap().scene, 3);
        drop(jobs);
        worker.join().unwrap();
        fs::remove_dir_all(tmp).unwrap();
    }
    #[test]
    fn exact_recovery() {
        let mut i = sample_item("Test", true, true);
        i.original = Some(vec![]);
        assert!(generate_emergency_reg_script(&[i.clone()]).contains("\"Test\"=-"));
        i.original = Some(vec![3, 0, 10]);
        assert!(generate_emergency_reg_script(&[i]).contains("hex:03,00,0a"));
    }
    #[test]
    fn backup_snapshot_roundtrip_and_reg_export() {
        let tmp =
            std::env::temp_dir().join(format!("lumi_startup_backup_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);

        let items = vec![
            sample_item("Weixin", true, true),
            sample_item("Telegram", true, false),
            sample_item("QQ", false, true),
        ];

        let snap = create_backup_in_dir(
            &tmp,
            &StartupQueueFile {
                items: items.clone(),
                scene: 0,
            },
            "unit_test",
        )
        .unwrap();
        assert_eq!(snap.items.len(), 3);

        let loaded = load_latest_backup_in_dir(&tmp).unwrap();
        assert_eq!(loaded.reason, "unit_test");
        assert_eq!(loaded.items[0].reg_name, "Weixin");

        let bytes = fs::read(tmp.join("emergency_restore.reg")).unwrap();
        assert_eq!(&bytes[..2], &[255, 254]);
        let reg_text = String::from_utf16(
            &bytes[2..]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| u16::from_le_bytes(*b))
                .collect::<Vec<_>>(),
        )
        .unwrap();
        assert!(reg_text.starts_with("Windows Registry Editor Version 5.00"));
        assert!(reg_text.contains("\"Weixin\"=hex:02,00,00,00,00,00,00,00,00,00,00,00"));
        assert!(reg_text.contains("\"Telegram\"=hex:03,00,00,00,00,00,00,00,00,00,00,00"));
        assert!(!reg_text.contains("\"QQ\"="));

        let _ = fs::remove_dir_all(&tmp);
    }
}
