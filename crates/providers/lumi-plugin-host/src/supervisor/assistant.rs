//! 只在已校验的管理管道上使用。插件无法注册自由文本动作或获得轻语上下文。
use super::*;

// 清单文本会出现在用户授权提示中。禁止换行、双向控制符和不可见分隔符伪装名称或版本。
fn displayable(s: &str) -> bool {
    !s.trim().is_empty() && !s.chars().any(|c| c.is_control() || matches!(c,
        '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}'))
}

impl Manager {
    fn assistant_available(&self, id: &str, entry: &Entry) -> bool {
        let m = &entry.candidate.manifest;
        !entry.candidate.is_dev
            && m.kind == lumi_sdk::PluginKind::Sidecar
            && !self.state.disabled.contains(id)
            && !self.unconfirmed.contains(id)
            && entry.error.is_none()
            && entry
                .worker
                .as_ref()
                .is_none_or(|w| w.status().state == "running")
            && m.capabilities
                .iter()
                .any(|x| x == rpc::STANDALONE_WINDOW_CAPABILITY)
            && displayable(&m.name)
            && displayable(&m.version)
    }

    pub(super) fn assistant_windows(&mut self, params: &Value) -> io::Result<Value> {
        let name = params["name"]
            .as_str()
            .ok_or_else(|| invalid("missing name"))?;
        // 已安装的标识始终保留给原插件，即使它已停用，也不能误选同名插件。
        let by_id = self.entries.contains_key(name);
        let mut windows = vec![];
        for (id, e) in &self.entries {
            let m = &e.candidate.manifest;
            if self.assistant_available(id, e)
                && (name.is_empty() || name == id || (!by_id && name == m.name))
            {
                windows.push(json!({"id":id,"name":m.name,"version":m.version}));
            }
        }
        windows.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
        if windows.len() == 1 && !name.is_empty() {
            let id = windows[0]["id"].as_str().unwrap();
            let e = self.entries.get_mut(id).unwrap();
            let token = crate::dev_config::random_suffix()?;
            e.assistant_preview = Some((
                token.clone(),
                Instant::now(),
                e.worker.as_ref().map(|w| w.status().attempt),
            ));
            windows[0]["ticket"] = json!(token);
        }
        Ok(json!({"windows":windows}))
    }

    pub(super) fn assistant_open(&mut self, params: &Value) -> io::Result<Value> {
        let id = request_id(params)?;
        let denied = || invalid("assistant window preview expired");
        // 匹配的票据在复核前消费。复核失败后即使状态恢复，也必须重新预览。
        let entry = self.entries.get_mut(id).ok_or_else(denied)?;
        if !entry
            .assistant_preview
            .as_ref()
            .is_some_and(|(token, _, _)| params["ticket"] == *token)
        {
            return Err(denied());
        }
        let (_, issued, live) = entry.assistant_preview.take().ok_or_else(denied)?;
        let entry = self.entries.get(id).ok_or_else(denied)?;
        if !self.assistant_available(id, entry)
            || params["version"] != entry.candidate.manifest.version
            || issued.elapsed() >= Duration::from_secs(120)
            || live != entry.worker.as_ref().map(|w| w.status().attempt)
        {
            return Err(denied());
        }
        // 安装目录可能刚刚替换而监听器尚在防抖。拒绝旧版本或切换至开发映射的目标。
        let fresh = load_candidates(&self.root)?;
        let current = fresh.get(id).ok_or_else(denied)?;
        if current.is_dev
            || current.executable != entry.candidate.executable
            || current.executable_stamp != entry.candidate.executable_stamp
            || current.manifest != entry.candidate.manifest
        {
            return Err(denied());
        }
        let attempt = live.unwrap_or(1);
        // 管理线程串行分发。上面的停用检查必须先于可能修改启停偏好的通用入口。
        let queued = self.ensure_started(id)
            && self.entries[id].worker.as_ref().is_some_and(|w| {
                let status = w.status();
                matches!(status.state, "starting" | "running")
                    && status.attempt == attempt
                    && w.assistant_open(attempt)
            });
        Ok(json!({"queued":queued}))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn assistant_six_manifests_discovery_and_revocation() {
        let root = std::env::temp_dir().join(crate::dev_config::random_suffix().unwrap());
        for id in [
            "tarot",
            "moyu-buddy",
            "netguard",
            "snap-translate",
            "startup",
            "wallpaper",
        ] {
            let dir = root.join("plugins").join(id);
            std::fs::create_dir_all(&dir).unwrap();
            let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../../plugins/plugin-{id}/manifest.json"));
            std::fs::copy(file, dir.join("manifest.json")).unwrap();
            std::fs::write(dir.join(format!("plugin-{id}.exe")), []).unwrap();
        }
        // 译影清单默认自启。隔离宿主初始化时停用，随后只恢复发现资格，避免启动占位程序。
        let mut state = PluginStateFile::default();
        state.disabled.insert("snap-translate".into());
        std::fs::write(
            root.join("plugin-state.json"),
            serde_json::to_vec(&state).unwrap(),
        )
        .unwrap();
        let mut m = Manager::new(
            root.clone(),
            Arc::new(SlotHub::new(|| true)),
            Default::default(),
            Default::default(),
            Default::default(),
            Default::default(),
        );
        assert!(m.state.disabled.remove("snap-translate"));
        let windows = m.assistant_windows(&json!({"name":""})).unwrap();
        assert_eq!(windows["windows"].as_array().unwrap().len(), 6);
        for w in windows["windows"].as_array().unwrap() {
            let id = w["id"].as_str().unwrap();
            let query = json!({"name":w["name"]});
            let ticket = m.assistant_windows(&query).unwrap()["windows"][0].clone();
            assert_eq!(ticket["id"], id);
            assert!(ticket["ticket"].is_string());
            assert!(m.entries[id].worker.is_none());
            m.state.disabled.insert(id.into());
            assert!(m.assistant_open(&ticket).is_err());
            assert_eq!(m.assistant_windows(&query).unwrap()["windows"], json!([]));
            m.state.disabled.remove(id);
            assert!(m.assistant_open(&ticket).is_err());
            assert!(m.entries[id].worker.is_none());
        }
        drop(m);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn assistant_ticket_is_scoped_to_live_installed_entry() {
        let root = std::env::temp_dir().join(crate::dev_config::random_suffix().unwrap());
        let dir = root.join("plugins/tarot");
        std::fs::create_dir_all(&dir).unwrap();
        let manifest = include_str!("../../../../plugins/plugin-tarot/manifest.json");
        std::fs::write(dir.join("manifest.json"), manifest).unwrap();
        std::fs::write(dir.join("plugin-tarot.exe"), []).unwrap();
        // 第二个插件故意用第一个插件的标识作为展示名。
        let other = root.join("plugins/other-window");
        std::fs::create_dir_all(&other).unwrap();
        let fixture = json!({
            "manifest_version":1,"id":"other-window","name":"tarot","version":"1.0.0",
            "kind":"sidecar","autostart":false,"entry":"plugin-other-window.exe",
            "protocol":{"min":1,"max":1},"capabilities":[rpc::STANDALONE_WINDOW_CAPABILITY],
            "slots":[{"id":"exclusive","mode":"exclusive","group":"sample","template":"status"}]
        });
        std::fs::write(other.join("manifest.json"), fixture.to_string()).unwrap();
        std::fs::write(other.join("plugin-other-window.exe"), []).unwrap();
        let mut m = Manager::new(
            root.clone(),
            Arc::new(SlotHub::new(|| true)),
            Default::default(),
            Default::default(),
            Default::default(),
            Default::default(),
        );
        let directory = m.assistant_windows(&json!({"name":""})).unwrap();
        assert_eq!(directory["windows"][0]["id"], "other-window");
        assert_eq!(directory["windows"][1]["id"], "tarot");
        let by_id = json!({"name":"tarot"});
        let single = m.assistant_windows(&by_id).unwrap();
        assert_eq!(single["windows"].as_array().unwrap().len(), 1);
        assert_eq!(single["windows"][0]["id"], "tarot");
        let p = json!({"name":"星语"});
        let t = m.assistant_windows(&p).unwrap()["windows"][0].clone();
        assert_eq!(t["id"], "tarot");
        assert!(t["ticket"].is_string());
        assert!(m.entries["tarot"].worker.is_none());
        m.state.disabled.insert("tarot".into());
        assert!(m.assistant_open(&t).is_err());
        assert!(m.state.disabled.contains("tarot"));
        assert_eq!(m.assistant_windows(&p).unwrap()["windows"], json!([]));
        assert_eq!(m.assistant_windows(&by_id).unwrap()["windows"], json!([]));
        m.state.disabled.clear();
        m.state.disabled.insert("other-window".into());
        assert!(m.entries["tarot"].assistant_preview.is_none());
        let expired = m.assistant_windows(&p).unwrap()["windows"][0].clone();
        m.entries
            .get_mut("tarot")
            .unwrap()
            .assistant_preview
            .as_mut()
            .unwrap()
            .1 -= Duration::from_secs(120);
        assert!(m.assistant_open(&expired).is_err());
        assert!(m.entries["tarot"].assistant_preview.is_none());
        let newer = m.assistant_windows(&p).unwrap()["windows"][0].clone();
        assert!(m.assistant_open(&t).is_err());
        assert!(m.entries["tarot"].assistant_preview.is_some());
        std::fs::write(dir.join("plugin-tarot.exe"), [1]).unwrap();
        assert!(m.assistant_open(&newer).is_err());
        assert!(m.entries["tarot"].assistant_preview.is_none());
        m.entries.get_mut("tarot").unwrap().candidate.manifest.name = "星\u{202e}语".into();
        assert_eq!(
            m.assistant_windows(&json!({"name":""})).unwrap()["windows"],
            json!([])
        );
        m.entries.get_mut("tarot").unwrap().candidate.manifest.name = "星语".into();
        m.entries.get_mut("tarot").unwrap().candidate.is_dev = true;
        assert_eq!(m.assistant_windows(&p).unwrap()["windows"], json!([]));
        drop(m);
        std::fs::remove_dir_all(root).unwrap();
    }
}
