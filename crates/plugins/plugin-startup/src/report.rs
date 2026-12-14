use crate::{
    backup,
    config::{LaunchCondition, StartupQueueFile, StartupSettings, SCENES},
    platform, registry, scheduler, worker,
};
use lumi_sdk::storage::{atomic_write, data_dir};
use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path};

/// 记录排队到派发的时间，不采集启动参数、路径或进程环境。
#[derive(Serialize, Deserialize, Default)]
pub struct Run {
    pub at: String,
    pub scene: String,
    pub dry: bool,
    #[serde(default)]
    pub real_test: bool,
    pub aborted: bool,
    pub total: usize,
    pub sent: usize,
    pub failed: usize,
    pub elapsed_ms: u64,
    pub rows: Vec<Row>,
}
#[derive(Serialize, Deserialize)]
pub struct Row {
    pub name: String,
    pub ms: u64,
    #[serde(default)]
    pub offset: u64,
    #[serde(default)]
    pub stage: u8,
    pub status: String,
}
impl Run {
    pub fn render(&self, previous: Option<&Self>) -> String {
        let mut text = format!(
            "{}    {} · {}{}    {} ms\n{} {} / {}    失败 {}    跳过 {}    未执行 {}\n",
            self.at,
            self.scene,
            if self.dry {
                "演练"
            } else if self.real_test {
                "实测"
            } else {
                "登录"
            },
            if self.aborted { " · 中止" } else { "" },
            self.elapsed_ms,
            if self.dry { "模拟" } else { "派发" },
            self.sent,
            self.total,
            self.failed,
            self.rows.len().saturating_sub(self.sent + self.failed),
            self.total.saturating_sub(self.rows.len())
        );
        if let Some(last) = previous {
            text.push_str(&format!(
                "较上次同场景 {:+} ms\n",
                self.elapsed_ms as i128 - last.elapsed_ms as i128
            ));
        }
        if !self.dry {
            if self.failed > 0 {
                text.push_str("建议先运行条件测试，核对路径和前置进程。\n")
            } else if let Some(row) = self
                .rows
                .iter()
                .max_by_key(|r| r.ms)
                .filter(|r| r.ms >= 3000)
            {
                text.push_str(&format!(
                    "{} 等待及派发耗时最长，可检查延迟与依赖。\n",
                    row.name
                ))
            }
        }
        if !self.dry && !self.aborted && self.rows.len() > 1 {
            let total: u64 = self.rows.iter().map(|r| r.ms).sum();
            if self.elapsed_ms > total + 2000 {
                text.push_str("阶段间隔累计较长，可缩短阶段间隔。\n")
            }
            if let Some(pair) = self.rows.windows(2).find(|p| {
                p[0].stage > 0
                    && p[0].stage == p[1].stage
                    && p[1].offset >= p[0].offset + p[0].ms
                    && p[0].ms > 1000
                    && p[1].ms > 1000
            }) {
                text.push_str(&format!(
                    "{} 与 {} 同阶段串行等待较长，若相互独立可提高并发再实测。\n",
                    pair[0].name, pair[1].name
                ));
            }
        }
        for row in &self.rows {
            text.push_str(&format!(
                "    {}    {} ms    {}    {}\n",
                row.name,
                row.ms,
                row.status,
                if row.stage > 0 {
                    format!(
                        "阶段 {} · +{} 至 +{} ms",
                        row.stage,
                        row.offset,
                        row.offset + row.ms
                    )
                } else {
                    String::new()
                }
            ));
        }
        text
    }
}
fn read(path: &Path) -> io::Result<Vec<Run>> {
    if !path.try_exists()? {
        return Ok(vec![]);
    }
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}
fn append(path: &Path, run: Run) -> io::Result<()> {
    let mut list = read(path)?;
    list.insert(0, run);
    list.truncate(30);
    atomic_write(path, &serde_json::to_vec(&list)?)
}
pub fn save(run: Run) -> io::Result<()> {
    append(&data_dir()?.join("startup_history.json"), run)
}
pub fn history() -> io::Result<(String, Vec<Run>)> {
    let list = read(&data_dir()?.join("startup_history.json"))?;
    if list.is_empty() {
        return Ok(("暂无记录，可先进行模拟演练。".into(), list));
    }
    let text = list
        .iter()
        .enumerate()
        .map(|(k, r)| {
            let prev = list[k + 1..].iter().find(|p| {
                p.scene == r.scene
                    && p.dry == r.dry
                    && p.real_test == r.real_test
                    && p.total == r.total
                    && !p.aborted
                    && (!r.real_test
                        || p.rows
                            .iter()
                            .all(|a| r.rows.iter().any(|b| b.name == a.name)))
            });
            r.render(prev)
        })
        .collect::<Vec<_>>()
        .join("\n");
    Ok((text, list))
}

/// 只读采样当前环境，无等待队列、应用派发或注册表写入。
pub fn inspect(q: &StartupQueueFile, cfg: &StartupSettings, id: &str) -> io::Result<String> {
    let selected = scheduler::prepare(q, None);
    let items = if id.is_empty() {
        selected.clone()
    } else {
        vec![q
            .items
            .iter()
            .find(|i| i.id == id)
            .ok_or_else(|| io::Error::other("启动项已变化"))?
            .clone()]
    };
    let network = scheduler::is_network_ready();
    let busy = cfg.adaptive && platform::busy();
    let login = registry::login_configured();
    let mut lines = vec![
        format!("{} · 当前条件测试（不启动应用）", SCENES[q.scene as usize]),
        format!(
            "Lumi 登录自启 {}    网络 {}    负载调度 {}",
            if login { "已登记" } else { "未检测到" },
            if network { "在线" } else { "离线" },
            if !cfg.adaptive {
                "关闭"
            } else if busy {
                "繁忙"
            } else {
                "正常"
            }
        ),
        backup::run_self_check(&q.items).summary(),
    ];
    if items.is_empty() {
        lines.push("当前场景没有已接管的项目。".into())
    }
    for i in &items {
        let pos = selected.iter().position(|j| j.id == i.id);
        let mut reasons = vec![];
        if pos.is_none() {
            reasons.push("未加入本场景")
        }
        if !worker::eligible(i) {
            reasons.push("路径无效、格式不支持或已保护")
        }
        if platform::target(&i.command)
            .as_deref()
            .is_some_and(platform::running)
        {
            reasons.push("已运行，将跳过")
        }
        if i.managed && i.source != crate::config::EntrySource::Manual {
            match registry::is_system_enabled(i.source, &i.reg_name) {
                Ok(true) => reasons.push("系统自启仍开启"),
                Err(_) => reasons.push("无法读取系统状态"),
                _ => {}
            }
        }
        if let Some(index) = pos {
            if selected[..index]
                .iter()
                .any(|j| j.command.eq_ignore_ascii_case(&i.command) && j.args == i.args)
            {
                reasons.push("队列中重复")
            }
            match i.condition {
                LaunchCondition::ProcessReady => match index
                    .checked_sub(1)
                    .and_then(|k| platform::target(&selected[k].command))
                {
                    None => reasons.push("缺少前置进程"),
                    Some(path) if !platform::running(&path) => reasons.push("前置进程尚未运行"),
                    _ => {}
                },
                LaunchCondition::NetworkReady if !network => reasons.push("等待联网"),
                _ => {}
            }
        }
        if !i.rules.empty() {
            let tasks = scheduler::prepare(q, Some(&i.id));
            let mut states = vec![];
            if let Some(task) = tasks.first() {
                for path in &task.probes {
                    states.push(platform::target(path).is_some_and(|p| platform::running(&p)))
                }
            }
            if i.rules.network {
                states.push(network)
            }
            if i.rules.idle {
                states.push(!platform::busy())
            }
            if !i.rules.passes(&states) {
                reasons.push("组合条件尚未满足")
            }
        }
        if busy {
            reasons.push("等待系统负载下降")
        }
        if reasons.is_empty() {
            reasons.push("当前条件满足")
        }
        lines.push(format!(
            "\n阶段 {}    {}    {} · 延迟 {} 秒\n{}",
            i.stage + 1,
            i.display_name,
            i.rule_label(),
            i.delay_secs,
            reasons.join(" · ")
        ));
    }
    Ok(lines.join("\n"))
}
#[test]
fn history_limit_and_corruption() {
    let p = std::env::temp_dir().join(format!("lumi-report-{}.json", std::process::id()));
    let _ = fs::remove_file(&p);
    for n in 0..32 {
        append(
            &p,
            Run {
                elapsed_ms: n,
                ..Default::default()
            },
        )
        .unwrap();
    }
    let v = read(&p).unwrap();
    assert_eq!(v.len(), 30);
    assert_eq!(v[0].elapsed_ms, 31);
    fs::write(&p, b"broken").unwrap();
    assert!(append(&p, Run::default()).is_err());
    assert_eq!(fs::read(&p).unwrap(), b"broken");
    fs::remove_file(p).unwrap();
}

#[test]
fn timeline_analysis_distinguishes_parallel_waits() {
    let mut run = Run {
        elapsed_ms: 4900,
        total: 2,
        sent: 2,
        rows: vec![
            Row {
                name: "A".into(),
                offset: 0,
                ms: 2100,
                status: "已派发".into(),
                stage: 1,
            },
            Row {
                name: "B".into(),
                offset: 2200,
                ms: 2400,
                status: "已派发".into(),
                stage: 1,
            },
        ],
        ..Default::default()
    };
    assert!(run.render(None).contains("可提高并发"));
    run.rows[1].offset = 0;
    assert!(!run.render(None).contains("可提高并发"));
    run.dry = true;
    assert!(!run.render(None).contains("可缩短"));
}
