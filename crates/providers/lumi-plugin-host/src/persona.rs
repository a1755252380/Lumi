//! 按连接订阅当前人格。只缓存摘要，不把人设或凭据放进通用快照、广播队列。
use lumi_core::config::AppConfig;
use lumi_sdk::{
    Manifest, PluginKind,
    rpc::{self, Call, Message, PersonaBinding},
};
use sha2::{Digest, Sha256};
use std::sync::Mutex;

#[derive(Default)]
pub(crate) struct Bindings(Mutex<State>);
#[derive(Default)]
struct State {
    revision: u64,
    active: Option<([u8; 32], [u8; 32])>,
}
impl Bindings {
    pub fn update(&self, config: &AppConfig) {
        let next = (config.plugins.enabled && config.plugins.share_persona_binding).then(|| {
            let identity = config.chat_identity();
            (
                Sha256::digest(identity.id.as_bytes()).into(),
                Sha256::digest(identity.system_prompt().as_bytes()).into(),
            )
        });
        let mut state = self.0.lock().unwrap();
        if state.active != next {
            state.active = next;
            state.revision = state.revision.wrapping_add(1);
        }
    }
    fn snapshot(&self, plugin: &str, last: Option<u64>) -> Option<PersonaBinding> {
        let state = self.0.lock().unwrap();
        let revision = if state.active.is_some() {
            state.revision
        } else {
            0
        };
        if last == Some(revision) {
            return None;
        }
        let binding = state.active.map(|(id, _)| {
            let hash = Sha256::new()
                .chain_update(b"lumi/persona-binding/v1\0")
                .chain_update(plugin.as_bytes())
                .chain_update(id)
                .finalize();
            format!("{hash:x}")
        });
        Some(PersonaBinding { binding, revision })
    }
}

/// 未请求的连接没有订阅。拒绝伪造身份参数，按已握手的清单判断能力。
#[derive(Default)]
pub(crate) struct Subscription {
    last: Option<u64>,
}
impl Subscription {
    pub fn request(
        &mut self,
        call: &Call,
        manifest: &Manifest,
        bindings: &Bindings,
    ) -> Option<Message> {
        let id = call.id?;
        if !call.params.is_null() {
            return Some(Message::failure(id, -32602, "expected null params"));
        }
        if manifest.kind != PluginKind::Sidecar
            || !manifest
                .capabilities
                .iter()
                .any(|c| c == rpc::PERSONA_BINDING)
        {
            return Some(Message::failure(
                id,
                -32003,
                "persona-binding capability required",
            ));
        }
        let current = bindings.snapshot(&manifest.id, None)?;
        self.last = Some(current.revision);
        Some(Message::success(id, serde_json::json!(current)))
    }
    pub fn changed(&mut self, plugin: &str, bindings: &Bindings) -> Option<Message> {
        let last = self.last?;
        let current = bindings.snapshot(plugin, Some(last))?;
        self.last = Some(current.revision);
        Some(Message::call(
            None,
            rpc::PERSONA_CHANGED,
            serde_json::json!(current),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn manifest() -> Manifest {
        serde_json::from_value(json!({
            "manifest_version":1,"id":"chat","name":"Chat","version":"1.0.0",
            "kind":"sidecar","protocol":{"min":1,"max":1},"entry":"chat.exe",
            "capabilities":["persona-binding"]
        }))
        .unwrap()
    }
    fn request(params: Value) -> Call {
        let Message::Call(call) = Message::call(Some(12), rpc::PERSONA_CURRENT, params) else {
            unreachable!()
        };
        call
    }
    #[test]
    fn sidecar_capability_and_null_params_required() {
        let mut manifest = manifest();
        manifest.validate().unwrap();
        let state = Bindings::default();
        let mut sub = Subscription::default();
        let forged = request(json!({"plugin":"chat"}));
        assert!(matches!(
            sub.request(&forged, &manifest, &state),
            Some(Message::Failure(_))
        ));
        manifest.kind = PluginKind::Data;
        assert!(manifest.validate().is_err());
        let call = request(Value::Null);
        assert!(matches!(
            sub.request(&call, &manifest, &state),
            Some(Message::Failure(_))
        ));
        manifest.kind = PluginKind::Sidecar;
        manifest.capabilities.clear();
        assert!(matches!(
            sub.request(&call, &manifest, &state),
            Some(Message::Failure(_))
        ));
        assert_eq!(sub.last, None);
    }
    #[test]
    fn subscribe_switch_revoke_and_reconnect() {
        let m = manifest();
        let mut cfg = AppConfig::default();
        let state = Bindings::default();
        state.update(&cfg);
        let mut sub = Subscription::default();
        let call = request(Value::Null);
        let reply = sub.request(&call, &m, &state).unwrap().result(12).unwrap();
        assert_eq!(reply, json!({"binding":null,"revision":0}));
        cfg.plugins.share_persona_binding = true;
        let mut p = lumi_core::persona::presets()["lumi"].clone();
        p.address = "private-address".into();
        p.identity = "secret-persona".into();
        cfg.personas_mut().custom.insert("private-id".into(), p);
        cfg.personas_mut().active = "private-id".into();
        state.update(&cfg);
        assert!(Subscription::default().changed("chat", &state).is_none());
        let Message::Call(change) = sub.changed("chat", &state).unwrap() else {
            panic!()
        };
        assert_eq!(change.method, rpc::PERSONA_CHANGED);
        let text = change.params.to_string();
        assert!(!text.contains("private") && !text.contains("secret"));
        let first: PersonaBinding = serde_json::from_value(change.params).unwrap();
        assert_ne!(
            first.binding,
            state.snapshot("other", None).unwrap().binding
        );
        state.update(&cfg);
        assert!(sub.changed("chat", &state).is_none());
        cfg.personas_mut()
            .custom
            .get_mut("private-id")
            .unwrap()
            .identity = "更新".into();
        state.update(&cfg);
        let edited = state.snapshot("chat", None).unwrap();
        assert_eq!(first.binding, edited.binding);
        assert!(edited.revision > first.revision);
        cfg.personas_mut().active = "bean".into();
        state.update(&cfg);
        let Message::Call(switch) = sub.changed("chat", &state).unwrap() else {
            panic!()
        };
        assert_ne!(switch.params["binding"], json!(first.binding));
        cfg.plugins.share_persona_binding = false;
        state.update(&cfg);
        let Message::Call(clear) = sub.changed("chat", &state).unwrap() else {
            panic!()
        };
        assert_eq!(clear.params, json!({"binding":null,"revision":0}));
        assert!(sub.changed("chat", &state).is_none());
        cfg.plugins.share_persona_binding = true;
        cfg.personas_mut().active = "private-id".into();
        state.update(&cfg);
        let again = Subscription::default()
            .request(&call, &m, &state)
            .unwrap()
            .result(12)
            .unwrap();
        assert_eq!(again["binding"], json!(first.binding));
    }
}
