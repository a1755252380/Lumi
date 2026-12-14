use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

use crate::config::{LaunchCondition, QueueItem};

#[derive(Debug, Clone)]
pub enum SchedulerEvent {
    Started {
        total: usize,
    },
    Waiting {
        index: usize,
        total: usize,
        name: String,
        reason: String,
        fraction: f32,
    },
    Launched {
        index: usize,
        total: usize,
        name: String,
        pid: Option<u32>,
        fraction: f32,
    },
    Skipped {
        index: usize,
        total: usize,
        name: String,
        fraction: f32,
    },
    Failed {
        index: usize,
        total: usize,
        name: String,
        error: String,
        fraction: f32,
    },
    Finished {
        failed: usize,
        dry: bool,
        launched: usize,
        total: usize,
        elapsed_secs: f32,
        aborted: bool,
    },
}

#[derive(Clone, Default)]
pub struct SchedulerControl {
    pub paused: Arc<AtomicBool>,
    current: Arc<std::sync::atomic::AtomicUsize>,
    skip: Arc<std::sync::atomic::AtomicUsize>,
    pub abort_all: Arc<AtomicBool>,
}

impl SchedulerControl {
    pub fn reset(&self) {
        self.paused.store(false, Ordering::SeqCst);
        self.skip.store(0, Ordering::SeqCst);
        self.abort_all.store(false, Ordering::SeqCst);
    }

    pub fn request_skip(&self) {
        self.skip
            .store(self.current.load(Ordering::SeqCst), Ordering::SeqCst);
    }

    pub fn request_abort(&self) {
        self.abort_all.store(true, Ordering::SeqCst);
    }
}

use crate::{config::StartupSettings, platform, worker};
enum Outcome {
    Sent,
    Skipped,
    Failed(String),
}
fn stopped(c: &SchedulerControl, index: usize) -> bool {
    c.abort_all.load(Ordering::SeqCst) || c.skip.load(Ordering::SeqCst) == index
}
// 暂停期间不消耗条件超时；任务号从 1 开始，跳过只影响当前显示的任务。
fn wait(ms: u64, c: &SchedulerControl, index: usize) -> bool {
    let mut left = ms;
    loop {
        if stopped(c, index) {
            return false;
        }
        if c.paused.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(40));
            continue;
        }
        if left == 0 {
            return true;
        }
        let n = left.min(25);
        std::thread::sleep(Duration::from_millis(n));
        left -= n;
    }
}
/// 单项实测只启动目标，其他依赖仅检测。先解析完整场景，保证上一项语义不变。
pub fn prepare(q: &crate::config::StartupQueueFile, only: Option<&str>) -> Vec<QueueItem> {
    let mut selected = q.selected();
    if let Some(id) = only {
        if let Some(item) = q
            .items
            .iter()
            .find(|i| i.id == id && !selected.iter().any(|s| s.id == id))
        {
            let mut i = item.clone();
            i.managed = true;
            selected.push(i);
        }
    }
    selected.sort_by_key(|i| i.stage);
    let mut last = String::new();
    for i in &mut selected {
        i.probes = i
            .rules
            .dependencies
            .iter()
            .map(|id| {
                q.items
                    .iter()
                    .find(|j| &j.id == id)
                    .map(|j| j.command.clone())
                    .unwrap_or_default()
            })
            .collect();
        if i.rules.previous || i.condition == LaunchCondition::ProcessReady {
            i.probes.push(last.clone())
        }
        last.clone_from(&i.command);
    }
    selected.retain(|i| only.is_none_or(|id| i.id == id));
    selected
}
fn execute(
    items: &[QueueItem],
    idx: usize,
    c: &SchedulerControl,
    dry: bool,
    cfg: &StartupSettings,
) -> Outcome {
    let i = &items[idx];
    let n = idx + 1;
    if dry {
        return if wait(100, c, n) {
            Outcome::Sent
        } else {
            Outcome::Skipped
        };
    }
    if !wait(0, c, n) {
        return Outcome::Skipped;
    }
    if !worker::eligible(i) {
        return Outcome::Failed("应用缺失或受保护".into());
    }
    if !wait(u64::from(i.delay_secs.min(300)) * 1000, c, n) {
        return Outcome::Skipped;
    }
    let mut paths = i.probes.clone();
    if paths.is_empty() && (i.rules.previous || i.condition == LaunchCondition::ProcessReady) {
        paths.push(
            idx.checked_sub(1)
                .map(|k| items[k].command.clone())
                .unwrap_or_default(),
        );
    }
    let probes: Vec<_> = paths
        .iter()
        .map(|s| platform::target(s).unwrap_or_default())
        .collect();
    if probes.iter().any(String::is_empty) && !i.rules.any {
        return Outcome::Failed("缺少前置进程".into());
    }
    let target = platform::target(&i.command);
    let mut spent = Duration::ZERO;
    loop {
        if !wait(0, c, n) {
            return Outcome::Skipped;
        }
        let start = Instant::now();
        let mut states: Vec<_> = probes
            .iter()
            .map(|s| !s.is_empty() && platform::running(s))
            .collect();
        if i.rules.network || i.condition == LaunchCondition::NetworkReady {
            states.push(is_network_ready())
        }
        let idle = !(cfg.adaptive || i.rules.idle) || !platform::busy();
        if i.rules.idle {
            states.push(idle)
        }
        if i.rules.passes(&states) && (!cfg.adaptive || idle) {
            break;
        }
        spent += start.elapsed() + Duration::from_millis(250);
        if spent >= Duration::from_secs(cfg.wait_timeout) {
            return Outcome::Failed("条件等待超时，已跳过".into());
        }
        if !wait(250, c, n) {
            return Outcome::Skipped;
        }
    }
    for attempt in 0..=cfg.retries {
        if target.as_deref().is_some_and(platform::running) || !wait(0, c, n) {
            return Outcome::Skipped;
        }
        match platform::launch(i) {
            Ok(()) => return Outcome::Sent,
            Err(e) if attempt == cfg.retries => return Outcome::Failed(e.to_string()),
            Err(_) => {
                if !wait(1000, c, n) {
                    return Outcome::Skipped;
                }
            }
        }
    }
    Outcome::Skipped
}
fn batch_end(items: &[QueueItem], start: usize, limit: usize) -> usize {
    let mut end = start + 1;
    while end < items.len()
        && end - start < limit
        && items[end].stage == items[start].stage
        && items[end].condition != LaunchCondition::ProcessReady
        && !items[end].rules.previous
        && items[end].rules.dependencies.is_empty()
    {
        end += 1
    }
    end
}
pub fn run_queue(
    mut items: Vec<QueueItem>,
    control: SchedulerControl,
    dry: bool,
    cfg: &StartupSettings,
    mut emit: impl FnMut(SchedulerEvent),
) -> crate::report::Run {
    let mut rows = vec![];
    let at = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    items.retain(|i| i.managed);
    items.sort_by_key(|i| i.stage);
    let total = items.len();
    let now = Instant::now();
    let mut launched = 0;
    let mut done = 0;
    let mut failed = 0;
    let mut seen = std::collections::HashSet::new();
    emit(SchedulerEvent::Started { total });
    while done < total && !control.abort_all.load(Ordering::SeqCst) {
        let start = done;
        let end = batch_end(&items, start, cfg.parallelism.clamp(1, 6));
        if start > 0
            && items[start].stage != items[start - 1].stage
            && !dry
            && !wait(1000 * cfg.stage_gap, &control, usize::MAX)
        {
            break;
        }
        let c = &control;
        let all = &items;
        std::thread::scope(|scope| {
            let (tx, rx) = std::sync::mpsc::channel();
            for (idx, i) in items.iter().enumerate().take(end).skip(start) {
                let name = i.display_name.clone();
                let index = idx + 1;
                control.current.store(index, Ordering::SeqCst);
                emit(SchedulerEvent::Waiting {
                    index,
                    total,
                    name,
                    reason: format!(
                        "阶段 {} · {} · {}s",
                        i.stage + 1,
                        i.rule_label(),
                        i.delay_secs
                    ),
                    fraction: done as f32 / total as f32,
                });
                let tx = tx.clone();
                let duplicate = !seen.insert((i.command.to_lowercase(), i.args.clone()));
                scope.spawn(move || {
                    let started = Instant::now();
                    let out = if duplicate {
                        Outcome::Skipped
                    } else {
                        execute(all, idx, c, dry, cfg)
                    };
                    let _ = tx.send((
                        idx,
                        out,
                        started.elapsed().as_millis() as u64,
                        started.duration_since(now).as_millis() as u64,
                    ));
                });
            }
            drop(tx);
            let mut active: Vec<_> = (start..end).collect();
            for (idx, out, ms, offset) in rx {
                active.retain(|k| *k != idx);
                done += 1;
                let index = done;
                let name = items[idx].display_name.clone();
                let fraction = done as f32 / total as f32;
                let status = match &out {
                    Outcome::Sent if dry => "模拟通过".into(),
                    Outcome::Sent => "已派发".into(),
                    Outcome::Skipped => "跳过".into(),
                    Outcome::Failed(err) => format!("失败 · {err}"),
                };
                rows.push(crate::report::Row {
                    name: name.clone(),
                    offset,
                    stage: items[idx].stage + 1,
                    ms,
                    status,
                });
                emit(match out {
                    Outcome::Sent => {
                        launched += 1;
                        SchedulerEvent::Launched {
                            index,
                            total,
                            name,
                            pid: None,
                            fraction,
                        }
                    }
                    Outcome::Skipped => SchedulerEvent::Skipped {
                        index,
                        total,
                        name,
                        fraction,
                    },
                    Outcome::Failed(error) => {
                        failed += 1;
                        SchedulerEvent::Failed {
                            index,
                            total,
                            name,
                            error,
                            fraction,
                        }
                    }
                });
                if let Some(&k) = active.last() {
                    control.current.store(k + 1, Ordering::SeqCst);
                    emit(SchedulerEvent::Waiting {
                        index: k + 1,
                        total,
                        name: items[k].display_name.clone(),
                        reason: items[k].rule_label().into(),
                        fraction,
                    });
                }
            }
        });
    }
    let aborted = control.abort_all.load(Ordering::SeqCst);
    let elapsed = now.elapsed();
    emit(SchedulerEvent::Finished {
        launched,
        total,
        failed,
        dry,
        elapsed_secs: elapsed.as_secs_f32(),
        aborted,
    });
    crate::report::Run {
        at,
        scene: String::new(),
        real_test: false,
        dry,
        aborted,
        total,
        sent: launched,
        failed,
        elapsed_ms: elapsed.as_millis() as u64,
        rows,
    }
}

#[cfg(windows)]
pub fn is_network_ready() -> bool {
    use windows::Win32::Networking::WinInet::{InternetGetConnectedState, INTERNET_CONNECTION};
    let mut flags = INTERNET_CONNECTION::default();
    unsafe { InternetGetConnectedState(&mut flags, 0).is_ok() }
}

#[cfg(not(windows))]
pub fn is_network_ready() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{EntrySource, RiskTier};

    fn dummy_item(name: &str, managed: bool) -> QueueItem {
        QueueItem {
            id: name.to_string(),
            reg_name: name.to_string(),
            display_name: name.to_string(),
            publisher: "HKCU\\Run".to_string(),
            source: EntrySource::HkcuRun,
            tier: RiskTier::Application,
            command: format!("C:\\{name}.exe"),
            args: vec![],
            delay_secs: 0,
            condition: LaunchCondition::FixedDelay,
            managed,
            missing: false,
            was_system_enabled: true,
            stage: 0,
            excluded: 0,
            original: None,
            launch_minimized: true,
            rules: Default::default(),
            probes: vec![],
        }
    }

    #[test]
    fn multi_rules_and_order() {
        let a = dummy_item("Alpha", true);
        let mut b = dummy_item("Beta", true);
        b.rules.dependencies.push(a.id.clone());
        b.rules.network = true;
        assert!(!b.rules.passes(&[true, false]));
        b.rules.any = true;
        assert!(b.rules.passes(&[true, false]));
        let mut q = crate::config::StartupQueueFile {
            items: vec![a, b],
            scene: 0,
        };
        q.validate_order().unwrap();
        let tasks = prepare(&q, Some("Beta"));
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].probes, vec![q.items[0].command.clone()]);
        assert_eq!(batch_end(&q.items, 0, 4), 1);
        q.items.swap(0, 1);
        assert!(q.validate_order().is_err());
        q.items[1].rules.dependencies.push("Beta".into());
        assert!(q.validate_order().is_err());
    }

    #[test]
    fn dragging_between_stages_inserts_at_target() {
        let a = dummy_item("Alpha", true);
        let mut b = dummy_item("Beta", true);
        b.stage = 3;
        let mut q = crate::config::StartupQueueFile {
            items: vec![a, b],
            scene: 0,
        };
        assert_eq!(crate::drop_index(&q, 0, 45.), 0);
        assert_eq!(crate::drop_index(&q, 0, 58.), 1);
        assert_eq!(crate::drop_index(&q, 1, -58.), 0);
        worker::move_item(&mut q, 0, worker::Edit::MoveTo(1)).unwrap();
        assert_eq!(q.items[1].id, "Alpha");
        assert_eq!(q.items[1].stage, 3);
    }

    #[test]
    #[ignore = "需要 Windows Explorer 和 rustc，仅编译并派发临时无界面程序"]
    fn isolated_real_launch() {
        use std::{fs, process::Command};
        let dir = std::env::temp_dir().join(format!(
            "Sequencer test {}-{}",
            std::process::id(),
            chrono::Local::now().timestamp_micros()
        ));
        fs::create_dir(&dir).unwrap();
        let source = dir.join("probe.rs");
        fs::write(
            &source,
            r#"#![windows_subsystem="windows"]
fn main(){
 let exe=std::env::current_exe().unwrap();
 std::fs::write(exe.with_extension("ok"),b"done").unwrap();
 std::thread::sleep(std::time::Duration::from_millis(1400));
}"#,
        )
        .unwrap();
        let exe = dir.join("Alpha.exe");
        let second = dir.join("Beta.exe");
        assert!(Command::new("rustc")
            .arg(&source)
            .arg("-o")
            .arg(&exe)
            .status()
            .unwrap()
            .success());
        fs::copy(&exe, &second).unwrap();
        let mut q = crate::config::StartupQueueFile::default();
        worker::add_manual(&mut q, &exe).unwrap();
        worker::add_manual(&mut q, &second).unwrap();
        assert!(worker::add_manual(&mut q, &exe).is_err());
        let single = prepare(&q, Some(&q.items[1].id));
        let cfg = StartupSettings {
            parallelism: 3,
            wait_timeout: 5,
            ..Default::default()
        };
        let run = run_queue(single, Default::default(), false, &cfg, |_| {});
        assert_eq!(run.sent, 1);
        let check = |p: &std::path::Path| {
            for _ in 0..80 {
                if p.with_extension("ok").exists() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            panic!("未收到测试程序的完成标记")
        };
        check(&second);
        assert!(!exe.with_extension("ok").exists());
        std::thread::sleep(Duration::from_millis(1700));
        fs::remove_file(second.with_extension("ok")).unwrap();
        let first = q.items[0].id.clone();
        q.items[1].rules.dependencies.push(first);
        let run = run_queue(prepare(&q, None), Default::default(), false, &cfg, |_| {});
        assert_eq!(run.sent, 2);
        check(&exe);
        check(&second);
        std::thread::sleep(Duration::from_millis(1800));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn dry_run_preserves_order_and_skips_unmanaged() {
        let items = vec![
            dummy_item("Clash", true),
            dummy_item("UnmanagedApp", false),
            dummy_item("Telegram", true),
            dummy_item("Weixin", true),
        ];
        let mut launched = Vec::new();
        run_queue(
            items,
            SchedulerControl::default(),
            true,
            &StartupSettings::default(),
            |ev| {
                if let SchedulerEvent::Launched { name, .. } = ev {
                    launched.push(name);
                }
            },
        );
        assert_eq!(launched, vec!["Clash", "Telegram", "Weixin"]);
    }

    #[test]
    fn stages_are_stable_and_dependencies_split_batches() {
        let mut a = dummy_item("A", true);
        a.stage = 2;
        let b = dummy_item("B", true);
        let mut c = dummy_item("C", true);
        c.condition = LaunchCondition::ProcessReady;
        let mut v = vec![b.clone(), c.clone(), a.clone()];
        assert_eq!(batch_end(&v, 0, 4), 1);
        v[1].condition = LaunchCondition::FixedDelay;
        assert_eq!(batch_end(&v, 0, 4), 2);
        let mut out = vec![];
        run_queue(
            vec![a, b.clone(), c, b],
            Default::default(),
            true,
            &Default::default(),
            |e| {
                if let SchedulerEvent::Launched { name, .. } = e {
                    out.push(name)
                }
            },
        );
        assert_eq!(out, ["B", "C", "A"]);
    }
    #[test]
    fn skip_while_paused_does_not_launch() {
        let ctrl = SchedulerControl::default();
        let mut count = 0;
        run_queue(
            vec![dummy_item("A", true)],
            ctrl.clone(),
            true,
            &Default::default(),
            |e| match e {
                SchedulerEvent::Waiting { .. } => {
                    ctrl.paused.store(true, Ordering::SeqCst);
                    ctrl.request_skip();
                }
                SchedulerEvent::Skipped { .. } => count += 1,
                _ => {}
            },
        );
        assert_eq!(count, 1);
    }
    #[test]
    fn timeout_does_not_dispatch() {
        let mut i = dummy_item("Waiting", true);
        i.command = std::env::current_exe()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        i.condition = LaunchCondition::ProcessReady;
        let cfg = StartupSettings {
            wait_timeout: 0,
            ..Default::default()
        };
        assert!(matches!(
            execute(
                &[dummy_item("Missing", true), i],
                1,
                &Default::default(),
                false,
                &cfg
            ),
            Outcome::Failed(_)
        ));
    }
    #[test]
    fn legacy_items_are_serial() {
        let mut v = serde_json::to_value(dummy_item("A", true)).unwrap();
        for key in ["stage", "original"] {
            v.as_object_mut().unwrap().remove(key);
        }
        let item: QueueItem = serde_json::from_value(v).unwrap();
        assert_eq!(item.stage, 0);
        assert_eq!(item.original, None);
        assert_eq!(StartupSettings::default().parallelism, 1);
    }
    #[test]
    fn abort_stops_remaining_items() {
        let items = vec![dummy_item("First", true), dummy_item("Second", true)];
        let ctrl = SchedulerControl::default();
        let ctrl_clone = ctrl.clone();
        let mut aborted_flag = false;
        let mut launched_count = 0;

        run_queue(
            items,
            ctrl,
            true,
            &StartupSettings::default(),
            |ev| match ev {
                SchedulerEvent::Launched { .. } => {
                    launched_count += 1;
                    ctrl_clone.request_abort();
                }
                SchedulerEvent::Finished { aborted, .. } => {
                    aborted_flag = aborted;
                }
                _ => {}
            },
        );

        assert_eq!(launched_count, 1);
        assert!(aborted_flag);
    }
}
