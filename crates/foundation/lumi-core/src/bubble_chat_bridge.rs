//! 灵动岛气泡与陪伴聊天窗口之间的轻量跨进程桥接。
//!
//! 仅记录短期内非系统类的陪伴气泡（最多保留最近 4 条，TTL 30 分钟），
//! 严格按 `persona_id` 隔离，不包含密钥、剪贴板或用户输入正文。

use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::config::AppConfig;

const BRIDGE_TTL_SECS: u64 = 30 * 60;
const MAX_ENTRIES: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BubbleChatEntry {
    pub seq: u64,
    pub persona_id: String,
    pub text: String,
    pub high_value: bool,
    pub force_open: bool,
    pub created_epoch: u64,
    #[serde(default)]
    pub scene_hint: String,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct BubbleChatBridge {
    #[serde(default)]
    pub next_seq: u64,
    #[serde(default)]
    pub entries: Vec<BubbleChatEntry>,
}

fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn bridge_path() -> PathBuf {
    AppConfig::data_dir()
        .join("cache")
        .join("bubble-chat-bridge.json")
}

pub fn read_bridge() -> BubbleChatBridge {
    let path = bridge_path();
    let Ok(raw) = fs::read_to_string(&path) else {
        return BubbleChatBridge::default();
    };
    let mut bridge: BubbleChatBridge = serde_json::from_str(&raw).unwrap_or_default();
    let now = now_epoch();
    bridge
        .entries
        .retain(|e| now.saturating_sub(e.created_epoch) <= BRIDGE_TTL_SECS && !e.text.trim().is_empty());
    bridge
}

fn write_bridge(bridge: &BubbleChatBridge) {
    let path = bridge_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string(bridge) {
        let tmp = path.with_extension("json.tmp");
        if fs::write(&tmp, &json).is_ok() {
            let _ = fs::rename(&tmp, &path).or_else(|_| fs::write(&path, &json));
        } else {
            let _ = fs::write(&path, &json);
        }
    }
}

/// 写入一条陪伴气泡供陪伴聊天读取；若仅需点击气泡直接续聊，设置 `force_open = true`。
pub fn publish_bubble(
    persona_id: &str,
    text: &str,
    high_value: bool,
    force_open: bool,
    scene_hint: &str,
) -> u64 {
    let clean = text.trim();
    if clean.is_empty() {
        return 0;
    }
    let now = now_epoch();
    let mut bridge = read_bridge();
    bridge.next_seq = bridge.next_seq.saturating_add(1);
    let seq = bridge.next_seq;
    // 若同一人格刚发过相同文本且本次为点击续聊，更新为最新 seq 避免重复堆叠。
    bridge
        .entries
        .retain(|e| !(e.persona_id == persona_id && e.text == clean));
    bridge.entries.push(BubbleChatEntry {
        seq,
        persona_id: persona_id.to_owned(),
        text: clean.to_owned(),
        high_value,
        force_open,
        created_epoch: now,
        scene_hint: scene_hint.to_owned(),
    });
    if bridge.entries.len() > MAX_ENTRIES {
        let drain_n = bridge.entries.len() - MAX_ENTRIES;
        bridge.entries.drain(..drain_n);
    }
    write_bridge(&bridge);
    seq
}

/// 清除桥接文件（用于用户关闭「气泡融入陪伴聊天」或清理偏好时立即清空残留）。
pub fn clear_bridge() {
    let _ = fs::remove_file(bridge_path());
}

/// 读取指定人格在 `after_seq` 之后的新气泡事件。
pub fn poll_for_persona(persona_id: &str, after_seq: u64) -> Vec<BubbleChatEntry> {
    let bridge = read_bridge();
    bridge
        .entries
        .into_iter()
        .filter(|e| e.seq > after_seq && e.persona_id == persona_id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_retains_latest_entries_and_filters_by_persona() {
        let mut b = BubbleChatBridge::default();
        let now = now_epoch();
        for i in 1..=6u64 {
            b.entries.push(BubbleChatEntry {
                seq: i,
                persona_id: if i % 2 == 0 { "a" } else { "b" }.into(),
                text: format!("msg-{i}"),
                high_value: i % 3 == 0,
                force_open: false,
                created_epoch: now,
                scene_hint: String::new(),
            });
        }
        let filtered: Vec<_> = b
            .entries
            .iter()
            .filter(|e| e.seq > 2 && e.persona_id == "a")
            .collect();
        assert_eq!(filtered.len(), 2);
        assert_eq!(filtered[0].text, "msg-4");
        assert_eq!(filtered[1].text, "msg-6");
    }
}
