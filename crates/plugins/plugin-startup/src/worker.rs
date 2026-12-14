use super::*;
use config::{EntrySource, QueueItem};
use lumi_sdk::storage::{atomic_write, data_dir};
use std::fs;

pub enum Edit {
    Init,
    Add,
    Remove,
    Rule(String),
    Media(i32),
    Scan,
    Clean(String),
    Toggle(bool),
    Move(isize),
    MoveTo(usize),
    Delay(i32),
    Stage,
    Export,
    Import,
    Backup,
    Restore(backup::BackupSnapshot),
    Scene(u8),
    Membership,
    Inspect,
    Browse(usize),
    Confirm(String),
    History,
    Release,
    Recheck,
}
pub struct Request(pub Edit, pub String);
type Undo = Vec<(EntrySource, String, Vec<u8>)>;

fn emergency(q: &StartupQueueFile) -> io::Result<()> {
    let text = backup::generate_emergency_reg_script(&q.items);
    atomic_write(
        &backup::backup_dir()?.join("emergency_restore.reg"),
        &backup::reg_bytes(&text),
    )
}

// 先持久化旧队列和逐项原始值。进程被强制终止时，下次初始化先回滚。
fn recover() -> io::Result<()> {
    let file = data_dir()?.join("pending.json");
    if !file.try_exists()? {
        return Ok(());
    }
    let (old, undo): (StartupQueueFile, Undo) = serde_json::from_slice(&fs::read(&file)?)?;
    let failed = undo_entries(undo, |source, name, bytes| {
        registry::raw(source, name).is_ok_and(|v| v == bytes)
            || registry::write_raw(source, name, bytes).is_ok()
    });
    if !failed.is_empty() {
        return Err(io::Error::other(format!(
            "还原失败，请检查权限后重试：{}",
            failed.join("、")
        )));
    }
    config::save_queue(&old)?;
    emergency(&old)?;
    fs::remove_file(file)
}
fn undo_entries(
    undo: Undo,
    mut restore: impl FnMut(EntrySource, &str, &[u8]) -> bool,
) -> Vec<String> {
    let mut failed = vec![];
    for (source, name, bytes) in undo.into_iter().rev() {
        if !restore(source, &name, &bytes) {
            failed.push(name)
        }
    }
    failed
}
#[test]
fn rollback_attempts_all_in_reverse() {
    let mut order = vec![];
    let undo = ["a", "b", "c"]
        .map(|s| (EntrySource::HkcuRun, s.to_string(), vec![]))
        .to_vec();
    let failed = undo_entries(undo, |_, name, _| {
        order.push(name.to_string());
        name != "b"
    });
    assert_eq!(order, ["c", "b", "a"]);
    assert_eq!(failed, ["b"]);
}
fn original(i: &QueueItem) -> Vec<u8> {
    i.original
        .clone()
        .unwrap_or_else(|| registry::payload(i.was_system_enabled))
}
fn commit(
    old: &StartupQueueFile,
    next: &mut StartupQueueFile,
    backup_first: bool,
) -> io::Result<()> {
    let mut checked = false;
    let mut undo = Undo::new();
    let mut changes = vec![];
    for i in &mut next.items {
        if i.source == EntrySource::Manual {
            continue;
        }
        let Some(prev) = old.items.iter().find(|p| p.id == i.id) else {
            continue;
        };
        if prev.managed == i.managed {
            continue;
        }
        let raw = registry::raw(i.source, &i.reg_name)?;
        let target = if i.managed {
            if !eligible(i) || i.reg_name.contains(['\r', '\n']) {
                return Err(io::Error::other("受保护、缺失或不支持的启动项"));
            }
            if !checked && !registry::login_configured() {
                return Err(io::Error::other(
                    "请先开启 Lumi 登录自启，确认新版宿主已生效",
                ));
            }
            checked = true;
            i.was_system_enabled = raw.first().is_none_or(|v| matches!(v, 2 | 6));
            i.original = Some(raw.clone());
            registry::payload(false)
        } else {
            original(prev)
        };
        undo.push((i.source, i.reg_name.clone(), raw));
        changes.push(target);
    }
    if undo.is_empty() {
        return config::save_queue(next);
    }
    if backup_first {
        backup::create_backup(old, "接管变更前")?;
    }
    let file = data_dir()?.join("pending.json");
    atomic_write(&file, &serde_json::to_vec(&(old, &undo))?)?;
    let result = (|| -> io::Result<()> {
        // 接管前导出包括新增项的应急文件，释放时保留旧文件直到回读成功。
        let mut union = next.clone();
        for i in &mut union.items {
            if let Some(p) = old.items.iter().find(|p| p.id == i.id && p.managed) {
                *i = p.clone();
            }
        }
        emergency(&union)?;
        for ((source, name, _), bytes) in undo.iter().zip(changes) {
            registry::write_raw(*source, name, &bytes)
                .map_err(|e| io::Error::other(format!("{name}：{e}")))?;
        }
        config::save_queue(next)?;
        emergency(next)?;
        fs::remove_file(file)
    })();
    if result.is_err() {
        recover()?
    }
    result
}
pub fn eligible(i: &QueueItem) -> bool {
    let path = std::path::Path::new(&i.command);
    i.tier != RiskTier::ProtectedSystem
        && path.is_absolute()
        && path.is_file()
        && path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("exe") || x.eq_ignore_ascii_case("lnk"))
}
/// 只对面板副本分组，避免切换场景时重写调度顺序。
pub fn group(i: &QueueItem, scene: u8) -> u8 {
    match (
        i.managed,
        i.excluded & (1 << scene) == 0,
        i.was_system_enabled,
    ) {
        (true, true, _) => 0,
        (false, _, true) => 1,
        _ => 2,
    }
}
pub(crate) fn panel_queue(q: &StartupQueueFile) -> StartupQueueFile {
    let mut view = q.clone();
    for i in &mut view.items {
        i.missing = if i.source == EntrySource::Manual {
            !eligible(i)
        } else {
            registry::missing_run(i)
        };
    }
    view.items.sort_by_key(|i| (group(i, q.scene), i.stage));
    view
}

/// 显示顺序与存储索引可能不同。仅交换同组位置，不改变其他场景略过项的相对位置。
pub(crate) fn move_item(q: &mut StartupQueueFile, k: usize, op: Edit) -> io::Result<()> {
    let key = |i: &QueueItem| (group(i, q.scene), i.stage);
    let mut order: Vec<_> = (0..q.items.len()).collect();
    order.sort_by_key(|&j| key(&q.items[j]));
    let from = order
        .iter()
        .position(|&j| j == k)
        .ok_or_else(|| io::Error::other("启动项不存在"))?;
    let to = match op {
        Edit::Move(step) => from.saturating_add_signed(step),
        Edit::MoveTo(to) => to,
        _ => unreachable!(),
    };
    let Some(&target) = order.get(to) else {
        return Ok(());
    };
    if matches!(op, Edit::MoveTo(_))
        && group(&q.items[target], q.scene) == group(&q.items[k], q.scene)
        && q.items[target].stage != q.items[k].stage
    {
        let stage = q.items[target].stage;
        let mut moved = q.items.remove(k);
        moved.stage = stage;
        q.items.insert(target, moved);
        return Ok(());
    }
    if key(&q.items[target]) != key(&q.items[k]) {
        return Err(io::Error::other("仅可在同一状态和阶段内调整顺序"));
    }
    let mut pos = from;
    while pos != to {
        let next = if pos < to { pos + 1 } else { pos - 1 };
        q.items.swap(order[pos], order[next]);
        pos = next;
    }
    Ok(())
}

pub(crate) fn add_manual(q: &mut StartupQueueFile, path: &std::path::Path) -> io::Result<()> {
    use sha2::{Digest, Sha256};
    let command = path
        .to_str()
        .ok_or_else(|| io::Error::other("无法读取路径"))?
        .to_owned();
    let display_name = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let target = platform::target(&command).unwrap_or_else(|| command.clone());
    let tier = registry::classify_entry(&display_name, &target)
        .ok_or_else(|| io::Error::other("不能添加 Lumi 自身"))?;
    if q.items
        .iter()
        .any(|i| i.command.eq_ignore_ascii_case(&command))
    {
        return Err(io::Error::other("该应用已在列表中"));
    }
    let item = QueueItem {
        id: format!("manual:{:x}", Sha256::digest(command.to_lowercase())),
        reg_name: String::new(),
        display_name,
        publisher: String::new(),
        source: EntrySource::Manual,
        tier,
        command,
        args: vec![],
        delay_secs: 0,
        condition: config::LaunchCondition::FixedDelay,
        managed: true,
        was_system_enabled: false,
        missing: false,
        stage: 0,
        excluded: 0,
        original: None,
        launch_minimized: false,
        rules: Default::default(),
        probes: vec![],
    };
    if !eligible(&item) {
        return Err(io::Error::other("请选择有效且未受保护的 EXE 或 LNK"));
    }
    q.items.push(item);
    Ok(())
}
fn apply(
    q: &mut StartupQueueFile,
    Request(op, id): Request,
    cfg: &StartupSettings,
) -> io::Result<String> {
    recover()?;
    *q = match config::load_queue() {
        Ok(queue) => queue,
        Err(e) if matches!(op, Edit::Restore(_)) && e.kind() == io::ErrorKind::InvalidData => {
            let Edit::Restore(snap) = op else {
                unreachable!()
            };
            let file = config::queue_file_path()?;
            atomic_write(&file.with_extension("corrupt.json"), &fs::read(&file)?)?;
            let restored = StartupQueueFile {
                scene: snap.scene,
                items: registry::scan_and_merge(&snap.items),
            };
            config::save_queue(&restored)?;
            *q = restored;
            return Ok("已从快照重建队列，请核对系统状态".into());
        }
        Err(e) => return Err(e),
    };
    let mut next = q.clone();
    let mut backup_first = cfg.auto_backup;
    let validate_order = !matches!(op, Edit::Init | Edit::Scan | Edit::Release);
    let msg = match op {
        Edit::Add => {
            let Some(path) = backup::pick(false, "应用与快捷方式\0*.exe;*.lnk\0\0")? else {
                return Ok(String::new());
            };
            add_manual(&mut next, &path)?;
            if registry::login_configured() {
                "已添加到 Lumi 队列"
            } else {
                "已添加，请启用 Lumi 登录自启以自动运行"
            }
        }
        Edit::Remove => {
            if next
                .items
                .iter()
                .any(|i| i.rules.dependencies.contains(&id))
            {
                return Err(io::Error::other("请先解除其他应用对它的依赖"));
            }
            next.items
                .retain(|i| i.id != id || i.source != EntrySource::Manual);
            "已从队列移除，原文件已保留"
        }
        Edit::Init | Edit::Scan => {
            next.items = registry::scan_and_merge(&q.items);
            if matches!(op, Edit::Init) {
                ""
            } else {
                "已刷新启动项"
            }
        }
        Edit::Clean(path) => {
            if next
                .items
                .iter()
                .any(|i| i.rules.dependencies.contains(&id))
            {
                return Err(io::Error::other("请先解除依赖"));
            }
            let i = q
                .items
                .iter()
                .find(|i| {
                    i.id == id
                        && i.command == path
                        && i.id == format!("{:?}:{}", i.source, i.reg_name.to_ascii_lowercase())
                })
                .ok_or_else(|| io::Error::other("启动项已变化，请重新扫描"))?;
            registry::remove_missing(i)?;
            q.items.retain(|i| i.id != id);
            config::save_queue(q)
                .map_err(|_| io::Error::other("已删除注册项，但队列保存失败，请重新扫描"))?;
            return Ok("已备份并删除失效注册项".into());
        }
        Edit::Recheck => {
            if cfg.enabled && cfg.auto_repress {
                registry::repress_managed_items(&q.items)?;
            }
            return Ok(String::new());
        }
        Edit::Export => {
            let Some(path) = backup::choose_file(true)? else {
                return Ok(String::new());
            };
            let portable = backup::portable(q)?;
            atomic_write(&path, &serde_json::to_vec_pretty(&portable)?)?;
            return Ok("已导出启动计划".into());
        }
        Edit::Backup => {
            backup::create_backup(q, "手动备份")?;
            return Ok("已备份".into());
        }
        Edit::Release => {
            for i in &mut next.items {
                i.managed = false;
            }
            backup_first = true;
            "已全部还原"
        }
        Edit::Restore(snap) => {
            next = backup::plan(q, &snap)?;
            backup::create_backup(q, "恢复前保护快照")?;
            backup_first = false;
            "已恢复选定快照"
        }
        Edit::Scene(scene) => {
            next.scene = scene;
            "已切换场景"
        }
        Edit::Inspect | Edit::Browse(_) | Edit::Confirm(_) | Edit::History => unreachable!(),
        _ => {
            let k = next
                .items
                .iter()
                .position(|i| i.id == id)
                .ok_or_else(|| io::Error::other("启动项不存在"))?;
            let i = &mut next.items[k];
            match op {
                Edit::Rule(key) => {
                    use config::LaunchCondition::*;
                    i.rules.previous |= i.condition == ProcessReady;
                    i.rules.network |= i.condition == NetworkReady;
                    i.condition = FixedDelay;
                    let r = &mut i.rules;
                    match key.as_str() {
                        "any" => r.any = !r.any,
                        "network" => r.network = !r.network,
                        "idle" => r.idle = !r.idle,
                        "previous" => r.previous = !r.previous,
                        "reset" => *r = Default::default(),
                        _ => {
                            if let Some(pos) = r.dependencies.iter().position(|id| id == &key) {
                                r.dependencies.remove(pos);
                            } else {
                                r.dependencies.push(key)
                            }
                        }
                    }
                    ""
                }
                Edit::Membership => {
                    if !i.managed {
                        return Err(io::Error::other("请先接管启动项"));
                    }
                    i.excluded ^= 1 << next.scene;
                    ""
                }
                Edit::Toggle(v) => {
                    if v && !cfg.enabled {
                        return Err(io::Error::other("请先启用开机排队调度"));
                    }
                    i.managed = v;
                    if v {
                        "已接管"
                    } else {
                        "已还原"
                    }
                }
                Edit::Move(_) | Edit::MoveTo(_) => {
                    move_item(&mut next, k, op)?;
                    ""
                }
                Edit::Stage => {
                    i.stage = (i.stage % 5 + 1) % 5;
                    ""
                }
                Edit::Delay(delta) => {
                    i.delay_secs = i.delay_secs.saturating_add_signed(delta).min(300);
                    ""
                }
                _ => unreachable!(),
            }
        }
    };
    next.validate()?;
    if !cfg.enabled
        && next
            .items
            .iter()
            .any(|i| i.managed && !q.items.iter().any(|prev| prev.id == i.id && prev.managed))
    {
        return Err(io::Error::other("请先启用调度或全部还原"));
    }
    // 阶段排序保持稳定，面板顺序与实际派发顺序保持一致。
    next.items.sort_by_key(|i| i.stage);
    if validate_order {
        next.validate_order()?;
    }
    commit(q, &mut next, backup_first)?;
    *q = next;
    Ok(msg.into())
}
pub(crate) struct Preview {
    path: std::path::PathBuf,
    digest: String,
    original: Option<Vec<u8>>,
}
impl Preview {
    pub(crate) fn open(path: std::path::PathBuf) -> io::Result<(Self, String)> {
        let snap = backup::read_checked(&path)?;
        let mut lines = vec![
            format!(
                "{}    {}    {}",
                snap.created_at,
                snap.reason,
                if snap.version == 1 {
                    "旧版 · 结构校验通过"
                } else {
                    "SHA-256 校验通过"
                }
            ),
            format!(
                "场景：{}    已接管 {} 项",
                config::SCENES[snap.scene as usize],
                snap.items.iter().filter(|i| i.managed).count()
            ),
        ];
        let original = match config::queue_file_path()? {
            p if p.try_exists()? => Some(fs::read(p)?),
            _ => None,
        };
        match config::load_queue() {
            Ok(current) => {
                let next = backup::plan(&current, &snap)?;
                for i in &next.items {
                    let old = current
                        .items
                        .iter()
                        .find(|v| v.id == i.id)
                        .is_some_and(|v| v.managed);
                    if old != i.managed {
                        lines.push(format!(
                            "{}  {}",
                            if i.managed { "将接管" } else { "将还原" },
                            i.display_name
                        ));
                    }
                }
                lines.push("确认后将先备份当前队列，再恢复接管状态、顺序和场景。".into());
            }
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                lines.push("队列已损坏。本次只重建文件，请另行核对 Windows 启动状态。".into())
            }
            Err(e) => return Err(e),
        }
        for i in snap.items.iter().filter(|i| i.managed) {
            lines.push(format!(
                "阶段 {}    {}    {}    {} 秒    {}",
                i.stage + 1,
                i.display_name,
                i.rule_label(),
                i.delay_secs,
                if i.excluded & (1 << snap.scene) == 0 {
                    "参与"
                } else {
                    "略过"
                }
            ));
        }
        Ok((
            Self {
                path,
                digest: snap.digest()?,
                original,
            },
            lines.join("\n"),
        ))
    }
    pub(crate) fn confirm(self) -> io::Result<backup::BackupSnapshot> {
        let current = config::queue_file_path()?;
        let bytes = if current.try_exists()? {
            Some(fs::read(current)?)
        } else {
            None
        };
        let snap = backup::read_checked(&self.path)?;
        if snap.digest()? != self.digest || self.original != bytes {
            return Err(io::Error::other("队列或快照已变化，请重新预览"));
        }
        Ok(snap)
    }
}
pub fn run(
    rx: mpsc::Receiver<Request>,
    tx: mpsc::Sender<UiCommand>,
    settings: Arc<Mutex<StartupSettings>>,
) {
    let mut q = StartupQueueFile::default();
    let mut preview: Option<Preview> = None;
    for mut req in rx {
        let init = matches!(req.0, Edit::Init);
        if init {
            for action in [4, 5] {
                if let Err(e) = media::update(action, &tx) {
                    let _ = tx.send(UiCommand::Feedback(e.to_string()));
                }
            }
        }
        if let Edit::Media(action) = req.0 {
            if let Err(e) = media::update(action, &tx) {
                let _ = tx.send(UiCommand::Feedback(e.to_string()));
            }
            continue;
        }
        if matches!(req.0, Edit::History) {
            match report::history() {
                Ok((text, list)) => {
                    let _ = tx.send(UiCommand::History(text, list));
                }
                Err(e) => {
                    let _ = tx.send(UiCommand::Feedback(e.to_string()));
                }
            }
            continue;
        }
        let cfg = settings.lock().unwrap().clone();
        if matches!(
            req.0,
            Edit::Import | Edit::History | Edit::Inspect | Edit::Browse(_)
        ) {
            preview = None;
            let mut page = 0;
            let mut count = 0;
            let result = match req.0 {
                Edit::Import => (|| {
                    // 外部文件不得用于重建损坏的注册表元数据。
                    config::load_queue()?;
                    let Some(path) = backup::choose_file(false)? else {
                        return Ok("已取消导入".into());
                    };
                    let (p, text) = Preview::open(path)?;
                    preview = Some(p);
                    count = 1;
                    Ok(text)
                })(),

                Edit::Inspect => {
                    config::load_queue().and_then(|current| report::inspect(&current, &cfg, &req.1))
                }
                Edit::Browse(k) => backup::catalog().and_then(|paths| {
                    count = paths.len();
                    page = k.min(count.saturating_sub(1));
                    let Some(path) = paths.get(page) else {
                        return Ok("暂无备份，请先创建快照。".into());
                    };
                    let (p, text) = Preview::open(path.clone())?;
                    preview = Some(p);
                    Ok(text)
                }),
                _ => unreachable!(),
            };
            let _ = tx.send(UiCommand::Detail(
                result.unwrap_or_else(|e| format!("检查失败：{e}")),
                preview
                    .as_ref()
                    .map(|p| p.digest.clone())
                    .unwrap_or_default(),
                page as i32,
                count as i32,
            ));
            continue;
        }
        let result = (|| {
            if let Edit::Confirm(ref digest) = req.0 {
                if !preview.as_ref().is_some_and(|p| p.digest == *digest) {
                    return Err(io::Error::other("当前预览已变化，请重新选择快照"));
                }
                let snap = preview
                    .take()
                    .ok_or_else(|| io::Error::other("请先预览快照"))?
                    .confirm()?;
                req.0 = Edit::Restore(snap);
            }
            apply(&mut q, req, &cfg)
        })();
        let boot = init && result.is_ok() && std::env::args_os().any(|x| x == "--boot-splash");
        let label = backup::load_latest_backup()
            .map(|s| format!("最近备份：{}", s.created_at))
            .unwrap_or_else(|e| {
                if e.kind() == io::ErrorKind::NotFound {
                    "暂无备份".into()
                } else {
                    "最新快照不可用，请检查备份历史".into()
                }
            });
        let msg = result.unwrap_or_else(|e| format!("操作失败：{e}"));
        if tx
            .send(UiCommand::Updated(panel_queue(&q), label, msg))
            .is_err()
        {
            break;
        }
        if boot && !q.selected().is_empty() {
            let _ = tx.send(UiCommand::Login);
        }
    }
}
