//! 聊天子进程独占写入。只保存用户明确选择的资料，不把聊天原文放入配置、插件快照或人格导出。
use lumi_core::{
    chat_context::{extract_local_summary, suggest_memory_candidates},
    config::AppConfig,
    dpapi::protect,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    io::Read,
    path::{Path, PathBuf},
};

const LIMIT: u64 = 12 * 1024 * 1024;
pub type Turns = Vec<(String, String)>;
/// 仅归纳未覆盖片段的滚动摘要，保留来源范围与版本号。
/// 修改或忘记长期记忆时立即失效，避免旧事实从摘要重新混入。
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct RollingSummary {
    pub version: u32,
    pub text: String,
    pub from_turn: usize,
    pub to_turn: usize,
    pub mode: String,
    pub updated: i64,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Thread {
    pub id: i64,
    pub turns: Turns,
    pub times: Vec<i64>,
    // 修改或忘记事实后，旧消息仅作本地展示，不得再进入模型上下文。
    pub cutoff: usize,
    #[serde(default)]
    pub summary: Option<RollingSummary>,
}
impl Thread {
    pub fn push(&mut self, q: String, a: String) {
        let now = chrono::Utc::now().timestamp_millis();
        if self.id == 0 {
            self.id = now;
        }
        self.turns.push((q, a));
        self.times.push(now);
        if self.turns.len() > 100 {
            self.turns.remove(0);
            self.times.remove(0);
            self.cutoff = self.cutoff.saturating_sub(1);
            if let Some(s) = &mut self.summary {
                s.from_turn = s.from_turn.saturating_sub(1);
                s.to_turn = s.to_turn.saturating_sub(1);
                if s.to_turn <= s.from_turn {
                    self.summary = None;
                }
            }
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Fact {
    pub text: String,
    pub source: String,
    pub updated: i64,
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vault {
    version: u8,
    owner: String,
    pub history: bool,
    pub enabled: bool,
    pub share: bool,
    #[serde(default)]
    pub summary_enabled: bool,
    #[serde(default)]
    pub model_summary_enabled: bool,
    #[serde(default)]
    pub suggest_memory: bool,
    #[serde(default)]
    pub token_budget: u64,
    pub current: Thread,
    pub archive: Vec<Thread>,
    pub facts: Vec<Fact>,
}

pub fn date(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

fn path(root: &Path, owner: &str) -> Result<PathBuf, String> {
    if owner.is_empty() || owner.len() > 100 {
        return Err("人格标识无效".into());
    }
    let name: String = owner.bytes().map(|b| format!("{b:02x}")).collect();
    Ok(root.join("companion").join(format!("{name}.bin")))
}
impl Vault {
    pub fn empty(owner: &str) -> Self {
        Self {
            version: 1,
            owner: owner.into(),
            ..Default::default()
        }
    }
    pub fn read(root: &Path, id: &str) -> Result<Self, String> {
        let file = match std::fs::File::open(path(root, id)?) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::empty(id)),
            Err(_) => return Err("无法读取记忆文件".into()),
        };
        let mut bytes = vec![];
        file.take(LIMIT + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "读取记忆失败")?;
        if bytes.len() as u64 > LIMIT || bytes.is_empty() {
            return Err("记忆文件大小异常".into());
        }
        let raw = protect(&bytes, false).map_err(|_| "无法用当前 Windows 账户解密")?;
        let v: Self = serde_json::from_slice(&raw).map_err(|_| "记忆格式无法识别")?;
        if v.version != 1
            || v.owner != id
            || v.facts.len() > 128
            || v.archive.len() > 12
            || std::iter::once(&v.current).chain(&v.archive).any(|t| {
                t.turns.len() > 100
                    || t.turns.len() != t.times.len()
                    || t.cutoff > t.turns.len()
                    || t.summary
                        .as_ref()
                        .is_some_and(|s| s.from_turn > s.to_turn || s.to_turn > t.turns.len())
            })
        {
            return Err("记忆版本或所属人格不匹配".into());
        }
        Ok(v)
    }
    pub fn write(&self, root: &Path) -> Result<(), String> {
        let plain = serde_json::to_vec(self).map_err(|_| "记忆编码失败")?;
        let bytes = protect(&plain, true).map_err(|_| "Windows 加密失败，未保存")?;
        if bytes.len() as u64 > LIMIT {
            return Err("历史过大，请先清除旧会话".into());
        }
        AppConfig::atomic_write(&path(root, &self.owner)?, &bytes)
            .map_err(|_| "本地写入失败，请检查空间和权限".into())
    }
    pub fn change(&mut self, op: &str, index: usize, input: &str) -> Result<(), String> {
        match op {
            "history" => {
                self.history = !self.history;
                if !self.history {
                    self.current = Thread::default();
                    self.archive.clear();
                }
            }
            "enable" => {
                self.enabled = !self.enabled;
                if !self.enabled {
                    self.share = false;
                    self.suggest_memory = false;
                }
            }
            "share" if self.enabled => self.share = !self.share,
            "summary-toggle" => {
                self.summary_enabled = !self.summary_enabled;
                if !self.summary_enabled {
                    self.model_summary_enabled = false;
                    self.current.summary = None;
                }
            }
            "summary-model-toggle" if self.summary_enabled => {
                self.model_summary_enabled = !self.model_summary_enabled;
            }
            "summary-clear" => {
                self.current.summary = None;
            }
            "suggest-toggle" if self.enabled => {
                self.suggest_memory = !self.suggest_memory;
            }
            "budget-cycle" => {
                self.token_budget = match self.token_budget {
                    0 => 10_000,
                    10_000 => 50_000,
                    _ => 0,
                };
            }
            "accept-suggestion" if self.enabled => {
                let text = input.trim();
                if text.is_empty() || text.chars().count() > 160 {
                    return Err("建议内容无效".into());
                }
                if self.facts.len() >= 128 {
                    return Err("已保存 128 条，请先整理记忆".into());
                }
                self.facts.push(Fact {
                    text: text.into(),
                    source: "对话建议（已确认）".into(),
                    updated: chrono::Utc::now().timestamp_millis(),
                });
            }
            "new" => {
                if self.history && !self.current.turns.is_empty() {
                    self.archive.insert(0, std::mem::take(&mut self.current));
                    self.archive.truncate(12);
                }
            }
            "wipe-history" => {
                self.current = Thread::default();
                self.archive.clear();
            }
            "remove-thread" if index < self.archive.len() => {
                self.archive.remove(index);
            }
            "add" | "edit" if self.enabled => {
                let text = input.trim();
                if text.is_empty() || text.chars().count() > 160 {
                    return Err("请填写 1 至 160 字的记忆".into());
                }
                let updated = chrono::Utc::now().timestamp_millis();
                if op == "add" {
                    if self.facts.len() >= 128 {
                        return Err("已保存 128 条，请先整理记忆".into());
                    }
                    self.facts.push(Fact {
                        text: text.into(),
                        source: "手动记录".into(),
                        updated,
                    });
                } else {
                    let item = self.facts.get_mut(index).ok_or("记忆已变更")?;
                    item.text = text.into();
                    item.updated = updated;
                    item.source = "手动修订".into();
                }
            }
            "forget" if index < self.facts.len() => {
                self.facts.remove(index);
            }
            "wipe-facts" => self.facts.clear(),
            _ => return Err("操作已失效，请重新打开记忆页".into()),
        }
        if matches!(op, "edit" | "forget" | "wipe-facts" | "share" | "enable") {
            self.current.cutoff = self.current.turns.len();
            self.current.summary = None;
        }
        Ok(())
    }

    /// 返回尚未归纳的对话片段范围 `[start, end)`，保留最近 `recent_keep` 轮原样发送。
    pub fn pending_summary_range(&self, recent_keep: usize) -> Option<(usize, usize)> {
        let start = self
            .current
            .summary
            .as_ref()
            .map_or(self.current.cutoff, |s| s.to_turn)
            .max(self.current.cutoff);
        let end = self.current.turns.len().saturating_sub(recent_keep);
        (end > start).then_some((start, end))
    }

    /// 写入新一版滚动摘要，保留最初来源起点并递增版本号。
    pub fn apply_summary(&mut self, text: String, from_turn: usize, to_turn: usize, mode: &str) {
        let clean = text.trim().to_string();
        if clean.is_empty() || to_turn <= from_turn || to_turn > self.current.turns.len() {
            return;
        }
        let (version, start) = match &self.current.summary {
            Some(prev) => (prev.version.saturating_add(1), prev.from_turn.min(from_turn)),
            None => (1, from_turn),
        };
        self.current.summary = Some(RollingSummary {
            version,
            text: clean,
            from_turn: start,
            to_turn,
            mode: mode.into(),
            updated: chrono::Utc::now().timestamp_millis(),
        });
    }

    /// 零费用本地提取：仅处理未归纳片段并更新滚动摘要。
    pub fn apply_local_summary(&mut self, recent_keep: usize) -> bool {
        let Some((start, end)) = self.pending_summary_range(recent_keep) else {
            return false;
        };
        let prev = self.current.summary.as_ref().map(|s| s.text.as_str());
        let text = extract_local_summary(prev, &self.current.turns[start..end], 240);
        if text.is_empty() {
            return false;
        }
        self.apply_summary(text, start, end, "local");
        true
    }

    /// 基于当前会话未截断片段生成可选记忆建议，绝不自动写入长期记忆。
    pub fn suggestions(&self, dismissed: &HashSet<String>) -> Vec<String> {
        if !self.enabled || !self.suggest_memory {
            return Vec::new();
        }
        let existing: Vec<String> = self.facts.iter().map(|f| f.text.clone()).collect();
        let slice = &self.current.turns[self.current.cutoff..];
        suggest_memory_candidates(slice, &existing)
            .into_iter()
            .filter(|item| !dismissed.contains(item))
            .collect()
    }
    pub fn relevant(&self, q: &str) -> String {
        if !self.enabled || !self.share || q.trim().is_empty() {
            return String::new();
        }
        // 中文相邻二字及英文词组匹配。只从确认过的事实选取，不检索聊天原文。
        let tokens = |s: &str| {
            let mut words = HashSet::new();
            for word in s.split(|ch: char| !ch.is_alphanumeric()) {
                let chars: Vec<_> = word.to_lowercase().chars().collect();
                if word.is_ascii() {
                    if chars.len() > 1 {
                        words.insert(word.to_lowercase());
                    }
                } else {
                    for pair in chars.windows(2) {
                        words.insert(pair.iter().collect());
                    }
                }
            }
            words
        };
        let keys = tokens(q);
        let mut scored = self
            .facts
            .iter()
            .filter_map(|f| {
                let tag_hit = f
                    .text
                    .split_whitespace()
                    .filter_map(|v| v.strip_prefix('#'))
                    .any(|tag| !tag.is_empty() && q.to_lowercase().contains(&tag.to_lowercase()));
                let n = tokens(&f.text).intersection(&keys).count() + usize::from(tag_hit) * 4;
                (n > 0).then_some((n, f))
            })
            .collect::<Vec<_>>();
        scored.sort_by_key(|(n, f)| std::cmp::Reverse((*n, f.updated)));
        let mut lines = vec![];
        let mut left = 190;
        for (_, f) in scored.into_iter().take(3) {
            let size = f.text.chars().count();
            if size <= left {
                lines.push(f.text.as_str());
                left -= size;
            }
        }
        lines.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chat_memory_round_trip_and_forget() {
        let dir = std::env::temp_dir().join(format!(
            "lumi-vault-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_micros()
        ));
        let mut v = Vault::read(&dir, "person-a").unwrap();
        assert!(!v.enabled && !v.share && !v.history);
        for op in ["history", "enable", "add"] {
            v.change(op, 0, "桌宠原型叫栗子").unwrap();
        }
        assert!(v.relevant("桌宠叫什么").is_empty());
        v.change("share", 0, "").unwrap();
        v.current.push("我".into(), "栗子".into());
        v.write(&dir).unwrap();
        let mut v = Vault::read(&dir, "person-a").unwrap();
        let file = path(&dir, "person-a").unwrap();
        assert!(!String::from_utf8_lossy(&std::fs::read(&file).unwrap()).contains("栗子"));
        assert_eq!(v.current.turns.len(), 1);
        assert_eq!(v.relevant("我的桌宠项目叫什么"), "桌宠原型叫栗子");
        assert!(Vault::read(&dir, "person-b").unwrap().facts.is_empty());
        v.change("edit", 0, "桌宠叫松果").unwrap();
        assert_eq!(v.current.cutoff, 1);
        assert_eq!(v.relevant("桌宠叫什么"), "桌宠叫松果");
        v.change("new", 0, "").unwrap();
        assert_eq!(v.archive.len(), 1);
        v.change("forget", 0, "").unwrap();
        v.write(&dir).unwrap();
        assert!(
            Vault::read(&dir, "person-a")
                .unwrap()
                .relevant("桌宠叫什么")
                .is_empty()
        );
        assert!(v.write(&file).is_err());
        std::fs::write(&file, b"broken").unwrap();
        assert!(Vault::read(&dir, "person-a").is_err());
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(dir.join("companion")).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn rolling_summary_incremental_and_invalidated_on_forget() {
        let mut v = Vault::empty("person-m5");
        v.change("enable", 0, "").unwrap();
        v.change("summary-toggle", 0, "").unwrap();
        v.change("suggest-toggle", 0, "").unwrap();
        for i in 0..8 {
            v.current.push(
                format!("第{i}轮，我们把桌宠原型叫栗子{i}"),
                format!("好的{i}"),
            );
        }
        // 只处理未归纳片段（保留最近 4 轮）
        assert_eq!(v.pending_summary_range(4), Some((0, 4)));
        assert!(v.apply_local_summary(4));
        let s1 = v.current.summary.as_ref().unwrap();
        assert_eq!(s1.version, 1);
        assert_eq!((s1.from_turn, s1.to_turn), (0, 4));
        assert_eq!(s1.mode, "local");

        // 无新增未归纳片段时不重复处理
        assert_eq!(v.pending_summary_range(4), None);

        // 追加新对话后仅处理 4..6 片段，版本递增且保留起点 0
        v.current.push("我喜欢喝乌龙茶".into(), "记住啦".into());
        v.current.push("明天一起写代码".into(), "没问题".into());
        assert_eq!(v.pending_summary_range(4), Some((4, 6)));
        assert!(v.apply_local_summary(4));
        let s2 = v.current.summary.as_ref().unwrap();
        assert_eq!(s2.version, 2);
        assert_eq!((s2.from_turn, s2.to_turn), (0, 6));

        // 可选记忆建议只返回候选，不自动写入 facts
        let candidates = v.suggestions(&HashSet::new());
        assert!(!candidates.is_empty());
        assert!(v.facts.is_empty());

        // 用户确认后才进入长期记忆
        v.change("accept-suggestion", 0, &candidates[0]).unwrap();
        assert_eq!(v.facts.len(), 1);
        assert_eq!(v.facts[0].source, "对话建议（已确认）");

        // 忘记记忆后，旧摘要必须立即失效，防止旧事实混入
        v.change("forget", 0, "").unwrap();
        assert!(v.current.summary.is_none());
        assert_eq!(v.current.cutoff, v.current.turns.len());
    }
}
