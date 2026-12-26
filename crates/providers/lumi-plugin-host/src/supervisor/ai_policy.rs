//! 仅由通过宿主身份校验的设置管理管道调用。插件不能提交自身授权。
use super::*;
use lumi_core::ai::PluginAccess;
use serde::Serialize;

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    route: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    identity: String,
    day: u64,
    rpm: u32,
}
impl Grant {
    fn valid(&self) -> bool {
        (self.route.is_empty()
            || lumi_core::config::BUBBLE_AI_PRESETS
                .iter()
                .any(|p| p.id == self.route))
            && (1..=10_000_000).contains(&self.day)
            && (1..=60).contains(&self.rpm)
    }
}

fn eligible(c: &Candidate) -> bool {
    !c.is_dev
        && c.manifest.kind == lumi_sdk::PluginKind::Sidecar
        && c.manifest
            .capabilities
            .iter()
            .any(|s| s == lumi_sdk::rpc::AI_GENERATE_CAPABILITY)
}

fn load_grant(root: &Path, id: &str) -> Option<Grant> {
    let path = file(root, id).ok()?;
    read_json::<Grant>(&path, 4096).ok().filter(Grant::valid)
}
fn file(root: &Path, id: &str) -> io::Result<PathBuf> {
    if !valid_id(id) {
        return Err(invalid("插件标识无效"));
    }
    Ok(root.join("ai-permissions").join(format!("{id}.json")))
}
pub(super) fn forget(root: &Path, id: &str) -> io::Result<()> {
    match std::fs::remove_file(file(root, id)?) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

type Probe = (lumi_core::ai::PluginSession, Arc<Mutex<Option<String>>>);

#[derive(Default)]
struct State {
    saved: Option<Grant>,
    live: Option<Arc<PluginAccess>>,
    probe: Option<Probe>,
}
pub(crate) struct Gate {
    id: String,
    #[cfg_attr(not(test), allow(dead_code))]
    identity: String,
    stop: Arc<AtomicBool>,
    state: Mutex<State>,
}
impl Gate {
    pub(crate) fn load(
        root: &Path,
        c: &Candidate,
        stop: Arc<AtomicBool>,
    ) -> io::Result<Option<Arc<Self>>> {
        if !eligible(c) {
            return Ok(None);
        }
        let id = c.manifest.id.clone();
        let saved = load_grant(root, &id);
        let identity = id.clone();
        Ok(Some(Arc::new(Self {
            id,
            identity,
            stop,
            state: Mutex::new(State {
                saved,
                live: None,
                probe: None,
            }),
        })))
    }

    /// 每次重连创建新授权对象，旧任务即使晚到也无法使用新连接的授权。
    pub(crate) fn connect(&self) -> Connection<'_> {
        let mut state = self.state.lock().unwrap();
        if let Some(old) = state.live.take() {
            old.revoke();
        }
        if let Ok(access) = PluginAccess::new(&self.id, self.stop.clone()) {
            if let Some(g) = &state.saved {
                let _ = access.authorize_route(g.day, g.rpm, &g.route);
            }
            state.live = Some(Arc::new(access));
        }
        Connection(self)
    }
    // 管理管道不能等待推理。探测只提交固定文本并丢弃模型正文，刷新列表读取状态。
    fn probe(&self) -> io::Result<()> {
        let mut state = self.state.lock().unwrap();
        if state
            .probe
            .as_ref()
            .is_some_and(|(session, result)| session.valid() && result.lock().unwrap().is_none())
        {
            return Err(invalid("正在测试"));
        }
        let session = state
            .live
            .as_ref()
            .ok_or_else(|| invalid("插件尚未连接"))?
            .session()
            .map_err(invalid)?;
        let result = Arc::new(Mutex::new(None));
        let job = session.clone();
        let output = result.clone();
        std::thread::Builder::new()
            .name("plugin-ai-probe".into())
            .spawn(move || {
                use lumi_core::{ai::Message, config::AppConfig};
                let outcome = AppConfig::path()
                    .ok()
                    .and_then(|p| AppConfig::load(&p).ok())
                    .ok_or_else(|| "无法读取渠道配置".to_owned())
                    .and_then(|cfg| {
                        job.run(
                            &cfg.island.bubble_ai,
                            &[Message::System("只回复 OK"), Message::User("ping")],
                            512,
                            None,
                        )
                    });
                *output.lock().unwrap() = Some(match outcome {
                    Ok(_) => "测试成功 · 已验证授权、限额和模型调用".into(),
                    Err(e) => format!("测试失败 · {e}"),
                });
            })?;
        state.probe = Some((session, result));
        Ok(())
    }
    fn change(&self, root: &Path, mut grant: Option<Grant>) -> io::Result<()> {
        if let Some(g) = &mut grant {
            if !g.valid() || self.stop.load(Relaxed) {
                return Err(invalid("限额无效或插件已停止，请刷新"));
            }
            g.identity = self.id.clone();
            write_config(&file(root, &self.id)?, g, true)?;
        } else {
            forget(root, &self.id)?;
        }
        let mut state = self.state.lock().unwrap();
        if let Some(access) = &state.live {
            access.revoke();
            if let Some(g) = &grant {
                access
                    .authorize_route(g.day, g.rpm, &g.route)
                    .map_err(invalid)?;
            }
        }
        state.saved = grant;
        Ok(())
    }
}
pub(crate) struct Connection<'a>(&'a Gate);
impl Connection<'_> {
    /// 获取当前连接绑定的活跃授权对象，供 session 在工作线程执行 AI 请求。
    pub(crate) fn access(&self) -> Option<Arc<PluginAccess>> {
        self.0.state.lock().unwrap().live.clone()
    }
}
impl Drop for Connection<'_> {
    fn drop(&mut self) {
        if let Some(a) = self.0.state.lock().unwrap().live.take() {
            a.revoke();
        }
    }
}

impl Manager {
    pub(super) fn ai_policy(&mut self, p: &Value) -> io::Result<Value> {
        let op = p["op"].as_str().ok_or_else(|| invalid("缺少操作"))?;
        if op != "list" {
            let id = request_id(p)?;
            let is_inactive = {
                let entry = self
                    .entries
                    .get(id)
                    .filter(|e| eligible(&e.candidate))
                    .ok_or_else(|| invalid("插件未声明 AI 能力"))?;
                entry.worker.is_none()
            };
            let gate = self
                .entries
                .get(id)
                .and_then(|e| e.worker.as_ref())
                .and_then(|w| w.ai.as_ref());
            match op {
                "test" => {
                    if !self
                        .entries
                        .get(id)
                        .and_then(|e| e.worker.as_ref())
                        .is_some_and(|w| w.status().state == "running")
                    {
                        return Err(invalid("插件尚未就绪"));
                    }
                    gate.ok_or_else(|| invalid("请先启用插件"))?.probe()?;
                }
                "save" => {
                    let gate = gate.ok_or_else(|| invalid("请先启用插件"))?;
                    if self
                        .entries
                        .get(id)
                        .and_then(|e| e.worker.as_ref())
                        .is_none_or(|w| w.status().state != "running")
                    {
                        return Err(invalid("插件尚未就绪"));
                    }
                    let route = match p.get("route") {
                        Some(Value::String(route)) => route.clone(),
                        None => gate
                            .state
                            .lock()
                            .unwrap()
                            .saved
                            .as_ref()
                            .map(|g| g.route.clone())
                            .unwrap_or_default(),
                        _ => return Err(invalid("渠道无效")),
                    };
                    let grant = Grant {
                        route,
                        identity: id.into(),
                        day: p["day"].as_u64().unwrap_or(0),
                        rpm: p["rpm"]
                            .as_u64()
                            .and_then(|r| r.try_into().ok())
                            .unwrap_or(0),
                    };
                    gate.change(&self.root, Some(grant))?;
                }
                "revoke" => {
                    if let Some(gate) = gate {
                        gate.change(&self.root, None)?;
                    } else {
                        forget(&self.root, id)?;
                    }
                }
                "stop" => {
                    self.check_startup_release(id)?;
                    self.stop(id)?;
                    if self.state.disabled.insert(id.to_owned()) {
                        self.save_state();
                    }
                }
                "start" if is_inactive => {
                    if self.state.disabled.remove(id) {
                        self.save_state();
                    }
                    self.reload(Some(id))?;
                }
                _ => return Err(invalid("操作已失效，请刷新")),
            }
        }
        let mut rows = Vec::new();
        for (id, e) in &self.entries {
            if !eligible(&e.candidate) {
                continue;
            }
            let gate = e.worker.as_ref().and_then(|w| w.ai.as_ref());
            let saved = match gate {
                Some(g) => g.state.lock().unwrap().saved.clone(),
                None => load_grant(&self.root, id),
            };
            let probe = gate.and_then(|g| {
                let state = g.state.lock().unwrap();
                let (session, result) = state.probe.as_ref()?;
                if !session.valid() {
                    return None;
                }
                let msg = result.lock().unwrap().clone();
                Some(json!({"pending":msg.is_none(),"message":msg}))
            });
            rows.push(json!({"id":id,"name":e.candidate.manifest.name,"version":e.candidate.manifest.version,"identity":id,
                "active":e.worker.is_some(),"ready":e.worker.as_ref().is_some_and(|w|w.status().state=="running"),
                "probe":probe,"grant":saved}));
        }
        Ok(json!({"rows":rows}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dev_config::load_installed_candidates;
    use std::sync::atomic::AtomicU64;

    fn assert_authorized(access: &PluginAccess, expected: bool, msg: &str) {
        // max_tokens = 0 在授权检查之后、账本预留和网络请求之前就会被拒绝，可安全探针授权状态。
        let cfg = lumi_core::config::BubbleAi {
            provider: "ollama".into(),
            base_url: "http://127.0.0.1:11434/v1".into(),
            model: "test-model".into(),
            api_key: "test-only".into(),
            ..Default::default()
        };
        let service = lumi_core::ai::AiService::from_selected(&cfg).unwrap();
        let err = access.generate(&service, "", "", 0).unwrap_err();
        if expected {
            assert_eq!(err, "插件请求超出长度限制", "{msg}");
        } else {
            assert!(
                err == "插件未获 AI 授权" || err == "插件已停止",
                "{msg}: unexpected error {err}"
            );
        }
    }

    fn temp_root(tag: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let n = SEQ.fetch_add(1, Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "lumi-ai-policy-test-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_installed_plugin(
        root: &Path,
        id: &str,
        version: &str,
        capabilities: &[&str],
        exe_bytes: &[u8],
    ) -> Candidate {
        let dir = root.join("plugins").join(id);
        std::fs::create_dir_all(&dir).unwrap();
        let exe_name = format!("plugin-{id}.exe");
        std::fs::write(dir.join(&exe_name), exe_bytes).unwrap();
        let manifest = json!({
            "manifest_version": 1,
            "id": id,
            "name": "Demo AI Plugin",
            "version": version,
            "kind": "sidecar",
            "entry": exe_name,
            "protocol": { "min": 1, "max": 1 },
            "capabilities": capabilities,
            "slots": []
        });
        std::fs::write(
            dir.join("manifest.json"),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();
        let mut all = load_installed_candidates(root).unwrap();
        all.remove(id).expect("installed candidate loaded")
    }

    #[test]
    fn ai_grant_legacy_route_and_validation() {
        let mut grant: Grant =
            serde_json::from_value(json!({"identity":"legacy-sha256","day":2000,"rpm":6})).unwrap();
        assert!(grant.valid() && grant.route.is_empty());
        let no_id: Grant = serde_json::from_value(json!({"day":2000,"rpm":6})).unwrap();
        assert!(no_id.valid() && no_id.identity.is_empty());
        grant.route = "https://untrusted.example".into();
        assert!(!grant.valid());
        grant.route = "custom".into();
        assert!(grant.valid());
        assert_eq!(serde_json::to_value(grant).unwrap()["route"], "custom");
    }
    #[test]
    fn gate_rejects_ineligible_and_dev_plugins() {
        let root = temp_root("ineligible");
        let no_cap = write_installed_plugin(&root, "demo-nocap", "1.0.0", &[], b"bin-v1");
        assert!(
            Gate::load(&root, &no_cap, Arc::new(AtomicBool::new(false)))
                .unwrap()
                .is_none()
        );

        let mut dev_cap =
            write_installed_plugin(&root, "demo-dev", "1.0.0", &["ai-generate"], b"bin-v1");
        dev_cap.is_dev = true;
        assert!(
            Gate::load(&root, &dev_cap, Arc::new(AtomicBool::new(false)))
                .unwrap()
                .is_none()
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn gate_persists_across_restart_and_update_until_revoked() {
        let root = temp_root("lifecycle");
        let cand_v1 =
            write_installed_plugin(&root, "demo-ai", "1.0.0", &["ai-generate"], b"bin-v1");
        let stop = Arc::new(AtomicBool::new(false));
        let gate = Gate::load(&root, &cand_v1, stop.clone())
            .unwrap()
            .expect("eligible gate");
        assert!(gate.state.lock().unwrap().saved.is_none());

        // 非法限额必须被拒绝，且不得落盘。
        assert!(
            gate.change(
                &root,
                Some(Grant {
                    route: String::new(),
                    identity: gate.identity.clone(),
                    day: 0,
                    rpm: 6,
                })
            )
            .is_err()
        );
        assert!(
            gate.change(
                &root,
                Some(Grant {
                    route: String::new(),
                    identity: gate.identity.clone(),
                    day: 2000,
                    rpm: 61,
                })
            )
            .is_err()
        );
        assert!(!file(&root, "demo-ai").unwrap().exists());

        // 正常保存授权并连接，验证活跃连接拿到授权且重连撤销旧句柄。
        let conn1 = gate.connect();
        gate.change(
            &root,
            Some(Grant {
                route: "zhipu".into(),
                identity: gate.identity.clone(),
                day: 5000,
                rpm: 12,
            }),
        )
        .unwrap();
        let live1 = gate.state.lock().unwrap().live.clone().unwrap();
        assert_authorized(&live1, true, "保存授权后活跃句柄应已授权");

        let conn2 = gate.connect();
        let live2 = gate.state.lock().unwrap().live.clone().unwrap();
        assert_authorized(&live1, false, "重连后旧句柄必须被撤销");
        assert_authorized(&live2, true, "重连后新句柄必须继承已保存授权");
        drop(conn2);
        drop(conn1);
        assert_authorized(&live2, false, "断开连接后句柄必须被撤销");

        // 模拟宿主重启：已保存授权可恢复。
        let gate_restarted = Gate::load(&root, &cand_v1, Arc::new(AtomicBool::new(false)))
            .unwrap()
            .expect("restarted gate");
        let restored = gate_restarted
            .state
            .lock()
            .unwrap()
            .saved
            .clone()
            .expect("grant restored after restart");
        assert_eq!(restored.route, "zhipu");
        assert_eq!(restored.day, 5000);
        assert_eq!(restored.rpm, 12);

        // 版本更新与可执行文件替换后仍保留原授权并直接生效。
        let cand_v2 = write_installed_plugin(
            &root,
            "demo-ai",
            "2.0.0",
            &["ai-generate"],
            b"bin-v2-updated",
        );
        let gate_v2 = Gate::load(&root, &cand_v2, Arc::new(AtomicBool::new(false)))
            .unwrap()
            .expect("v2 gate");
        assert_eq!(gate_v2.identity, "demo-ai");
        let restored_v2 = gate_v2
            .state
            .lock()
            .unwrap()
            .saved
            .clone()
            .expect("grant preserved after plugin update");
        assert_eq!(restored_v2.day, 5000);
        assert_eq!(restored_v2.rpm, 12);
        let _conn_v2 = gate_v2.connect();
        let live_v2 = gate_v2.state.lock().unwrap().live.clone().unwrap();
        assert_authorized(&live_v2, true, "更新插件后应直接继承授权");

        // 兼容旧版写入的 SHA-256 identity 文件。
        write_config(
            &file(&root, "demo-ai").unwrap(),
            &json!({"identity":"old-sha256-hash","day":3000,"rpm":8}),
            true,
        )
        .unwrap();
        let legacy_loaded = load_grant(&root, "demo-ai").expect("legacy grant loaded");
        assert_eq!(legacy_loaded.day, 3000);
        assert_eq!(legacy_loaded.rpm, 8);

        // 显式撤销必须删除磁盘文件并立即撤销活跃句柄。
        let _conn3 = gate_restarted.connect();
        let live3 = gate_restarted.state.lock().unwrap().live.clone().unwrap();
        assert_authorized(&live3, true, "重启重连后应已授权");
        gate_restarted.change(&root, None).unwrap();
        assert_authorized(&live3, false, "撤销后活跃句柄必须立即失效");
        assert!(!file(&root, "demo-ai").unwrap().exists());

        // 停止标志置位后拒绝保存新授权。
        stop.store(true, Relaxed);
        assert!(
            gate.change(
                &root,
                Some(Grant {
                    route: String::new(),
                    identity: gate.identity.clone(),
                    day: 1000,
                    rpm: 2,
                })
            )
            .is_err()
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod tarot_e2e;
