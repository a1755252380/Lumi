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
const HOT_TURN_LIMIT: usize = 200;
pub type Turns = Vec<(String, String)>;
/// 仅归纳未覆盖片段的滚动摘要，保留来源范围与版本号。
/// 遗忘长期记忆时立即失效，避免旧事实从摘要重新混入。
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

/// 按聊天段落/天沉淀的第一人称情感日记，用于跨天与长年累月的连续记忆。
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct DiaryEntry {
    pub date: String,
    pub text: String,
    pub tags: Vec<String>,
    pub updated: i64,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Thread {
    pub id: i64,
    pub turns: Turns,
    pub times: Vec<i64>,
    // 保留截断边界字段以兼容旧数据；编辑记忆不再破坏当前连续对话。
    pub cutoff: usize,
    #[serde(default)]
    pub summary: Option<RollingSummary>,
}
impl Thread {
    /// 追加一轮对话；超过热区上限时返回被移出的最旧一轮 `(ts, q, a)` 以便写入按月加密分片。
    pub fn push(&mut self, q: String, a: String) -> Option<(i64, String, String)> {
        let now = chrono::Utc::now().timestamp_millis();
        if self.id == 0 {
            self.id = now;
        }
        self.turns.push((q, a));
        self.times.push(now);
        if self.turns.len() > HOT_TURN_LIMIT {
            let (old_q, old_a) = self.turns.remove(0);
            let old_ts = self.times.remove(0);
            self.cutoff = self.cutoff.saturating_sub(1);
            if let Some(s) = &mut self.summary {
                s.from_turn = s.from_turn.saturating_sub(1);
                s.to_turn = s.to_turn.saturating_sub(1);
                if s.to_turn <= s.from_turn {
                    self.summary = None;
                }
            }
            return Some((old_ts, old_q, old_a));
        }
        None
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Fact {
    pub text: String,
    pub source: String,
    pub updated: i64,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub tags: Vec<String>,
}
fn default_true() -> bool {
    true
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vault {
    version: u8,
    #[serde(default)]
    pub revision: u64,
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
    #[serde(default)]
    pub confirm_memory_before_send: bool,
    /// 非流式微信模式下检测到严重 AI 腔/禁语/列表出戏时，静默纠偏重试 1 次（默认开启）。
    #[serde(default = "default_true")]
    pub ooc_retry_enabled: bool,
    pub current: Thread,
    pub archive: Vec<Thread>,
    #[serde(default)]
    pub agenda: crate::appointments::Agenda,
    pub facts: Vec<Fact>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub memos: Vec<String>,
    // 仅本地使用的助手偏好，不参与人格提示、日记、摘要或插件同步。
    #[serde(default)]
    pub assistant_local: bool,
    #[serde(default)]
    pub assistant_no_plugins: bool,
    #[serde(default)]
    pub assistant_learn: bool,
    #[serde(default)]
    pub assistant_focus: Option<u16>,
    #[serde(default)]
    pub assistant_recent: Option<(u16,u8)>,
    #[serde(default)]
    pub assistant_suggest: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assistant_suggest_next_day: Option<String>,
    #[serde(default)]
    pub diaries: Vec<DiaryEntry>,
    #[serde(default)]
    pub voice_samples: Vec<(String, String)>,
    #[serde(skip)]
    pub pending_shards: Vec<(i64, String, String)>,
}

pub fn auto_tags(text: &str) -> Vec<String> {
    const RULES: &[(&str, &[&str])] = &[
        ("称呼", &["叫我", "称呼", "昵称", "名字", "外号"]),
        ("关系", &["前女友", "前男友", "女朋友", "男朋友", "家人", "妈妈", "爸爸", "朋友", "闺蜜", "兄弟", "对象", "老公", "老婆"]),
        ("饮食", &["吃", "喝", "咖啡", "茶", "火锅", "面", "粥", "辣", "甜", "饭", "外卖", "忌口"]),
        ("工作", &["加班", "工作", "上班", "下班", "项目", "代码", "面试", "开会", "老板", "同事", "写代码"]),
        ("健康", &["发烧", "感冒", "头疼", "医院", "体检", "生病", "失眠", "睡不着", "熬夜", "胃痛", "药"]),
        ("情绪", &["想你", "难过", "委屈", "开心", "累", "崩溃", "孤单", "焦虑", "压力", "开心", "高兴"]),
        ("约定", &["约定", "答应", "一起", "下次", "周末", "明天", "下周", "计划", "打算"]),
        ("旧事", &["以前", "当年", "那时候", "上次", "曾经", "大学", "高中", "小时候", "老家"]),
        ("宠物", &["猫", "狗", "橘猫", "小猫", "小狗", "宠物"]),
        ("习惯", &["习惯", "喜欢", "不喜欢", "讨厌", "偏好", "每天", "总是"]),
    ];
    let mut tags = Vec::new();
    for (tag, kws) in RULES {
        if kws.iter().any(|k| text.contains(k)) {
            tags.push((*tag).to_string());
            if tags.len() >= 4 {
                break;
            }
        }
    }
    tags
}

pub fn month_key(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|t| t.with_timezone(&chrono::Local).format("%Y-%m").to_string())
        .unwrap_or_else(|| "unknown".into())
}

fn shard_dir(root: &Path, owner: &str) -> Result<PathBuf, String> {
    if owner.is_empty() || owner.len() > 100 {
        return Err("人格标识无效".into());
    }
    let name: String = owner.bytes().map(|b| format!("{b:02x}")).collect();
    Ok(root.join("companion").join(format!("{name}_history")))
}

/// 将溢出的历史轮次按月追加写入独立 DPAPI 加密分片（零外部依赖，避免主库膨胀）。
pub fn append_monthly_shards(
    root: &Path,
    owner: &str,
    items: &[(i64, String, String)],
) -> Result<(), String> {
    if items.is_empty() {
        return Ok(());
    }
    let dir = shard_dir(root, owner)?;
    let mut by_month: std::collections::BTreeMap<String, Vec<(i64, String, String)>> =
        std::collections::BTreeMap::new();
    for item in items {
        by_month
            .entry(month_key(item.0))
            .or_default()
            .push(item.clone());
    }
    for (month, batch) in by_month {
        let file_path = dir.join(format!("{month}.bin"));
        let mut existing: Vec<(i64, String, String)> = match std::fs::read(&file_path) {
            Ok(bytes) if !bytes.is_empty() && (bytes.len() as u64) <= LIMIT => {
                let raw = protect(&bytes, false).map_err(|_| "无法解密历史分片")?;
                serde_json::from_slice(&raw).unwrap_or_default()
            }
            _ => Vec::new(),
        };
        existing.extend(batch);
        let plain = serde_json::to_vec(&existing).map_err(|_| "历史分片编码失败")?;
        let enc = protect(&plain, true).map_err(|_| "历史分片加密失败")?;
        if (enc.len() as u64) <= LIMIT {
            AppConfig::atomic_write(&file_path, &enc)
                .map_err(|_| "写入历史分片失败")?;
        }
    }
    Ok(())
}

/// 列出某人格已归档的按月分片名称（按时间倒序）。
#[allow(dead_code)]
pub fn list_history_months(root: &Path, owner: &str) -> Vec<String> {
    let Ok(dir) = shard_dir(root, owner) else {
        return Vec::new();
    };
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut months: Vec<String> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            name.strip_suffix(".bin").map(ToString::to_string)
        })
        .collect();
    months.sort();
    months.reverse();
    months
}

/// 按需读取某个月份的加密历史分片。
#[allow(dead_code)]
pub fn read_history_month(
    root: &Path,
    owner: &str,
    month: &str,
) -> Result<Vec<(i64, String, String)>, String> {
    if month.is_empty() || month.contains(['/', '\\', '.']) {
        return Err("月份标识无效".into());
    }
    let file_path = shard_dir(root, owner)?.join(format!("{month}.bin"));
    let bytes = std::fs::read(&file_path).map_err(|_| "未找到对应月份的历史分片")?;
    if bytes.is_empty() || (bytes.len() as u64) > LIMIT {
        return Err("历史分片大小异常".into());
    }
    let raw = protect(&bytes, false).map_err(|_| "无法解密历史分片")?;
    serde_json::from_slice(&raw).map_err(|_| "历史分片格式无法识别".into())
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
            ooc_retry_enabled: true,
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
            || v.agenda.items.len()>32
            || v.memos.len() > 128 || v.memos.iter().any(|m| m.chars().count() > 1000)
            || v.assistant_focus.is_some_and(|n| !(1..=240).contains(&n))
            || v.assistant_suggest_next_day.as_deref().is_some_and(|s| {
                chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_err()
            })
            || v.facts.len() > 128
            || v.archive.len() > 12
            || v.diaries.len() > 60
            || v.voice_samples.len() > 64
            || std::iter::once(&v.current).chain(&v.archive).any(|t| {
                t.turns.len() > HOT_TURN_LIMIT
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
    pub fn write(&mut self, root: &Path) -> Result<(), String> {
        // 独立轻语和嵌入页可能同时拥有旧副本。写锁与密文分离，避免原子替换导致锁失效。
        let target = path(root, &self.owner)?;
        std::fs::create_dir_all(root.join("companion")).map_err(|_| "无法创建记忆目录")?;
        let guard = std::fs::File::options().write(true).create(true).truncate(false)
            .open(target.with_extension("lock")).map_err(|_| "无法打开记忆写锁")?;
        guard.try_lock().map_err(|_| "记忆正在保存，请稍后重试")?;
        if Self::read(root, &self.owner)?.revision != self.revision {
            return Err("另一窗口已更新资料，请重新加载后再操作".into());
        }
        let old = self.revision;
        self.revision = old.checked_add(1).ok_or("资料版本异常")?;
        let result = self.write_locked(root);
        if result.is_err() { self.revision = old; }
        result
    }

    fn write_locked(&self, root: &Path) -> Result<(), String> {
        if !self.pending_shards.is_empty() {
            append_monthly_shards(root, &self.owner, &self.pending_shards)?;
        }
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
                    pinned: false,
                    tags: auto_tags(text),
                });
            }
            "new" => {
                if self.history && !self.current.turns.is_empty() {
                    for ((q, a), ts) in self
                        .current
                        .turns
                        .iter()
                        .zip(&self.current.times)
                    {
                        self.pending_shards.push((*ts, q.clone(), a.clone()));
                    }
                    self.archive.insert(0, std::mem::take(&mut self.current));
                    self.archive.truncate(12);
                }
            }
            "wipe-history" => {
                self.current = Thread::default();
                self.archive.clear();
                self.diaries.clear();
            }
            "remove-thread" if index < self.archive.len() => {
                self.archive.remove(index);
            }
            "pin" if self.enabled && index < self.facts.len() => {
                self.facts[index].pinned = !self.facts[index].pinned;
            }
            "confirm-toggle" if self.enabled => {
                self.confirm_memory_before_send = !self.confirm_memory_before_send;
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
                    let tags = auto_tags(text);
                    let pinned = tags.iter().any(|t| t == "称呼" || t == "关系");
                    self.facts.push(Fact {
                        text: text.into(),
                        source: "手动记录".into(),
                        updated,
                        pinned,
                        tags,
                    });
                } else {
                    let item = self.facts.get_mut(index).ok_or("记忆已变更")?;
                    item.text = text.into();
                    item.updated = updated;
                    item.source = "手动修订".into();
                    item.tags = auto_tags(text);
                }
            }
            "forget" if index < self.facts.len() => {
                self.facts.remove(index);
            }
            "wipe-facts" => self.facts.clear(),
            "ooc-retry-toggle" => self.ooc_retry_enabled = !self.ooc_retry_enabled,
            "voice-clear" => self.voice_samples.clear(),
            _ => return Err("操作已失效，请重新打开记忆页".into()),
        }
        // 遗忘记忆时立刻让旧滚动摘要失效，避免被忘掉的事实从摘要回流；
        // 但不再粗暴截断当前正在聊的连续上下文（cutoff），保持微信式连贯感。
        if matches!(op, "forget" | "wipe-facts") {
            self.current.summary = None;
        }
        Ok(())
    }

    /// 追加当前对话轮次；如热区溢出则暂存到 `pending_shards`，由 `write` 落盘到按月分片。
    pub fn push_turn(&mut self, q: String, a: String) {
        if let Some(evicted) = self.current.push(q, a) {
            self.pending_shards.push(evicted);
        }
    }

    /// 记录一篇第一人称情感日记（按天/段落沉淀），最多保留 60 篇。
    pub fn record_diary(&mut self, text: String) {
        let clean = text.trim();
        if clean.is_empty() {
            return;
        }
        let now = chrono::Utc::now().timestamp_millis();
        let entry = DiaryEntry {
            date: date(now),
            text: clean.chars().take(280).collect(),
            tags: auto_tags(clean),
            updated: now,
        };
        if let Some(last) = self.diaries.last_mut()
            && last.text == entry.text
        {
            last.updated = now;
            return;
        }
        self.diaries.push(entry);
        if self.diaries.len() > 60 {
            let overflow = self.diaries.len() - 60;
            self.diaries.drain(0..overflow);
        }
    }

    /// 零膨胀冲突消解：应用后台提炼出的 ADD / UPDATE / REMOVE 记忆补丁。
    #[allow(dead_code)]
    pub fn apply_memory_patch(&mut self, op: &str, old_match: &str, new_text: &str) -> bool {
        if !self.enabled {
            return false;
        }
        let now = chrono::Utc::now().timestamp_millis();
        match op.to_uppercase().as_str() {
            "ADD" => {
                let text = new_text.trim();
                if text.is_empty() || text.chars().count() > 160 || self.facts.len() >= 128 {
                    return false;
                }
                if self.facts.iter().any(|f| f.text.trim() == text) {
                    return false;
                }
                let tags = auto_tags(text);
                let pinned = tags.iter().any(|t| t == "称呼" || t == "关系");
                self.facts.push(Fact {
                    text: text.into(),
                    source: "自动整理".into(),
                    updated: now,
                    pinned,
                    tags,
                });
                true
            }
            "UPDATE" => {
                let needle = old_match.trim();
                let replacement = new_text.trim();
                if needle.is_empty() || replacement.is_empty() || replacement.chars().count() > 160
                {
                    return false;
                }
                if let Some(item) = self.facts.iter_mut().find(|f| f.text.contains(needle)) {
                    item.text = replacement.into();
                    item.updated = now;
                    item.source = "自动更新".into();
                    item.tags = auto_tags(replacement);
                    return true;
                }
                false
            }
            "REMOVE" => {
                let needle = old_match.trim();
                if needle.is_empty() {
                    return false;
                }
                let before = self.facts.len();
                self.facts.retain(|f| !f.text.contains(needle));
                if self.facts.len() != before {
                    self.current.summary = None;
                    return true;
                }
                false
            }
            _ => false,
        }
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

    /// 零费用本地提取：仅处理未归纳片段并更新滚动摘要（保留更完整的情感与约定细节）。
    pub fn apply_local_summary(&mut self, recent_keep: usize) -> bool {
        let Some((start, end)) = self.pending_summary_range(recent_keep) else {
            return false;
        };
        let prev = self.current.summary.as_ref().map(|s| s.text.as_str());
        let text = extract_local_summary(prev, &self.current.turns[start..end], 480);
        if text.is_empty() {
            return false;
        }
        self.apply_summary(text, start, end, "local");
        true
    }

    /// 常驻关系基石（Always-On Core Memory）：已置顶或标注称呼/关系的事实，每轮稳定带入。
    pub fn core_memory_block(&self) -> String {
        if !self.enabled || !self.share {
            return String::new();
        }
        let mut out = Vec::new();
        let mut left = 320usize;
        for f in &self.facts {
            let is_core = f.pinned
                || f.tags.iter().any(|t| t == "称呼" || t == "关系");
            if !is_core {
                continue;
            }
            let len = f.text.chars().count();
            if len <= left {
                out.push(format!("- {}", f.text.trim()));
                left = left.saturating_sub(len + 3);
            }
            if out.len() >= 8 {
                break;
            }
        }
        out.join("\n")
    }

    /// 最近若干篇第一人称情感日记，拼入稳定前情锚点。
    pub fn recent_diaries_block(&self, limit: usize) -> String {
        if !self.enabled || !self.share || self.diaries.is_empty() || limit == 0 {
            return String::new();
        }
        let start = self.diaries.len().saturating_sub(limit);
        self.diaries[start..]
            .iter()
            .map(|d| format!("[{}] {}", d.date, d.text))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// 记录一条“很像 TA”的真实问答样本（用于跨模型 Few-shot 锚定语感），最多保留 64 条。
    pub fn add_voice_sample(&mut self, user_text: &str, reply_text: &str) -> bool {
        let u: String = user_text
            .trim()
            .replace(['\r', '\n'], " ")
            .chars()
            .take(100)
            .collect();
        let p: String = reply_text
            .trim()
            .replace(['\r', '\n'], " ")
            .chars()
            .take(120)
            .collect();
        if u.chars().count() < 2 || p.chars().count() < 2 {
            return false;
        }
        if self.voice_samples.iter().any(|(eu, ep)| eu == &u && ep == &p) {
            return false;
        }
        if self.voice_samples.len() >= 64 {
            self.voice_samples.remove(0);
        }
        self.voice_samples.push((u, p));
        true
    }

    /// 批量合并从聊天记录导入提取的真实原话样本，返回新增条数。
    pub fn merge_voice_samples(&mut self, pairs: &[(String, String)]) -> usize {
        let mut added = 0usize;
        for (u, p) in pairs {
            if self.add_voice_sample(u, p) {
                added += 1;
            }
        }
        added
    }

    /// 动态匹配与当前语境最相近的真实原话样本（Few-shot 防跨模型人设漂移）。
    /// 当当前输入没有命中关键词时，均匀抽取最新与代表性样本兜底，确保每次换模型都有语感锚点。
    pub fn match_voice_samples(&self, query: &str, limit: usize) -> Vec<(String, String)> {
        if self.voice_samples.is_empty() || limit == 0 {
            return Vec::new();
        }
        let q_tokens = tokenize_terms(query);
        let q_tags: HashSet<String> = auto_tags(query).into_iter().collect();
        let mut scored: Vec<(usize, usize)> = self
            .voice_samples
            .iter()
            .enumerate()
            .map(|(i, (u, p))| {
                let mut score = tokenize_terms(u).intersection(&q_tokens).count() * 2;
                let s_tags: HashSet<String> = auto_tags(&format!("{u} {p}")).into_iter().collect();
                score += s_tags.intersection(&q_tags).count() * 3;
                (score, i)
            })
            .collect();
        // 高分优先；同分时优先较新的样本（后收录的更贴合用户近期校准）。
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
        scored
            .into_iter()
            .take(limit)
            .map(|(_, i)| self.voice_samples[i].clone())
            .collect()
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

    /// 零膨胀 BM25 + 主题/情绪标签加权 + 时间衰减检索。
    /// 只从已确认事实与情感日记中召回，不扫描未确认聊天原文。
    pub fn relevant(&self, q: &str) -> String {
        self.relevant_with_now(q, chrono::Utc::now().timestamp_millis())
    }

    pub fn relevant_with_now(&self, q: &str, now_ms: i64) -> String {
        if !self.enabled || !self.share || q.trim().is_empty() {
            return String::new();
        }
        let q_terms = tokenize_terms(q);
        let q_tags: HashSet<String> = auto_tags(q).into_iter().collect();
        let q_lower = q.to_lowercase();

        // 收集候选文档（事实 + 情感日记）
        let mut docs: Vec<(String, Vec<String>, i64, Vec<String>)> = Vec::new();
        for f in &self.facts {
            let mut tags = f.tags.clone();
            if tags.is_empty() {
                tags = auto_tags(&f.text);
            }
            docs.push((f.text.clone(), tags, f.updated, tokenize_vec(&f.text)));
        }
        for d in &self.diaries {
            let text = format!("[{}] {}", d.date, d.text);
            let mut tags = d.tags.clone();
            if tags.is_empty() {
                tags = auto_tags(&d.text);
            }
            docs.push((text, tags, d.updated, tokenize_vec(&d.text)));
        }
        if docs.is_empty() {
            return String::new();
        }

        let n_docs = docs.len() as f64;
        let avg_dl = (docs.iter().map(|d| d.3.len()).sum::<usize>() as f64 / n_docs).max(1.0);
        let mut df: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for (_, _, _, terms) in &docs {
            let uniq: HashSet<&String> = terms.iter().collect();
            for t in uniq {
                *df.entry(t.clone()).or_insert(0) += 1;
            }
        }

        const K1: f64 = 1.2;
        const B: f64 = 0.75;
        let mut scored: Vec<(f64, i64, &str)> = docs
            .iter()
            .filter_map(|(text, tags, updated, terms)| {
                let dl = terms.len().max(1) as f64;
                let mut bm25 = 0.0;
                for qt in &q_terms {
                    let tf = terms.iter().filter(|t| *t == qt).count() as f64;
                    if tf > 0.0 {
                        let doc_freq = *df.get(qt).unwrap_or(&0) as f64;
                        let idf = ((n_docs - doc_freq + 0.5) / (doc_freq + 0.5) + 1.0).ln();
                        bm25 += idf * (tf * (K1 + 1.0)) / (tf + K1 * (1.0 - B + B * dl / avg_dl));
                    }
                }
                let explicit_tag_hit = text
                    .split_whitespace()
                    .filter_map(|v| v.strip_prefix('#'))
                    .any(|tag| !tag.is_empty() && q_lower.contains(&tag.to_lowercase()));
                let auto_tag_hits = tags.iter().filter(|t| q_tags.contains(*t)).count();
                let score = bm25
                    + if explicit_tag_hit { 4.0 } else { 0.0 }
                    + (auto_tag_hits as f64) * 1.4;
                if score <= 0.0 {
                    return None;
                }
                // 温和时间衰减：90 天半衰期，保留老回忆但略微偏重近期牵挂
                let age_days = ((now_ms - *updated).max(0) as f64) / 86_400_000.0;
                let decay = 1.0 / (1.0 + age_days / 90.0);
                Some((score * (0.65 + 0.35 * decay), *updated, text.as_str()))
            })
            .collect();

        scored.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(b.1.cmp(&a.1))
        });

        let mut lines = Vec::new();
        let mut left = 380usize;
        for (_, _, text) in scored.into_iter().take(5) {
            let size = text.chars().count();
            if size <= left {
                lines.push(text);
                left -= size;
            }
        }
        lines.join("\n")
    }
}

fn tokenize_vec(s: &str) -> Vec<String> {
    let mut words = Vec::new();
    for word in s.split(|ch: char| !ch.is_alphanumeric()) {
        let chars: Vec<_> = word.to_lowercase().chars().collect();
        if word.is_ascii() {
            if chars.len() > 1 {
                words.push(word.to_lowercase());
            }
        } else {
            for pair in chars.windows(2) {
                words.push(pair.iter().collect());
            }
        }
    }
    words
}

pub(crate) fn tokenize_terms(s: &str) -> HashSet<String> {
    tokenize_vec(s).into_iter().collect()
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
        v.agenda.items.push(crate::appointments::Appointment::new(
            "明天面试","2030-02-01 12:00","","2030-02-01 18:00",0).unwrap());
        let mut stale = v.clone();
        v.memos.push("私人备忘".into());
        v.current.push("我".into(), "栗子".into());
        v.write(&dir).unwrap();
        assert!(stale.write(&dir).is_err());
        assert!(Vault::read(&dir, "person-b").unwrap().memos.is_empty());
        assert_eq!(Vault::read(&dir, "person-a").unwrap().memos, ["私人备忘"]);
        let mut v = Vault::read(&dir, "person-a").unwrap();
        let file = path(&dir, "person-a").unwrap();
        assert!(!String::from_utf8_lossy(&std::fs::read(&file).unwrap()).contains("栗子"));
        assert_eq!(v.agenda.items[0].topic,"明天面试");
        assert!(v.relevant("面试").is_empty());
        assert!(Vault::read(&dir,"person-b").unwrap().agenda.items.is_empty());
        assert_eq!(v.current.turns.len(), 1);
        assert_eq!(v.relevant("我的桌宠项目叫什么"), "桌宠原型叫栗子");
        assert!(Vault::read(&dir, "person-b").unwrap().facts.is_empty());
        v.change("edit", 0, "桌宠叫松果").unwrap();
        // 编辑事实不再粗暴截断正在进行的连续对话
        assert_eq!(v.current.cutoff, 0);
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
        // 确认归档时已同步写入按月分片
        let months = list_history_months(&dir, "person-a");
        assert!(!months.is_empty());
        let sharded = read_history_month(&dir, "person-a", &months[0]).unwrap();
        assert_eq!(sharded.len(), 1);
        assert_eq!(sharded[0].1, "我");
        assert!(v.write(&file).is_err());
        std::fs::write(&file, b"broken").unwrap();
        assert!(Vault::read(&dir, "person-a").is_err());
        let _ = std::fs::remove_dir_all(&dir);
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

        // 忘记记忆后，旧摘要必须立即失效，防止旧事实混入，但保留连续对话
        v.change("forget", 0, "").unwrap();
        assert!(v.current.summary.is_none());
        assert_eq!(v.current.cutoff, 0);
    }

    #[test]
    fn bm25_tag_retrieval_core_memory_and_patch() {
        let mut v = Vault::empty("person-wechat");
        for op in ["enable", "share"] {
            v.change(op, 0, "").unwrap();
        }
        v.change("add", 0, "她平时叫我小宇，我们是最好的朋友").unwrap();
        v.change("add", 0, "以前加班太晚总爱去楼下喝砂锅粥").unwrap();
        v.record_diary("他今天发烧了很没精神，我叮嘱他多喝热水早点睡。".into());

        // 称呼/关系类自动进入常驻基石
        let core = v.core_memory_block();
        assert!(core.contains("小宇"));

        // 通过情绪/主题标签（工作/饮食/健康）即使字面不完全一致也能召回
        let hit_work = v.relevant("今天写代码好累，饿了");
        assert!(hit_work.contains("砂锅粥"));
        let hit_health = v.relevant("头疼得厉害，想吃药");
        assert!(hit_health.contains("发烧"));

        // 零膨胀冲突消解 UPDATE / REMOVE
        assert!(v.apply_memory_patch("UPDATE", "砂锅粥", "最近戒夜宵了，晚上不喝砂锅粥"));
        assert!(v.relevant("晚上喝点啥").contains("戒夜宵"));
        assert!(v.apply_memory_patch("REMOVE", "戒夜宵", ""));
        assert!(!v.relevant("砂锅粥").contains("戒夜宵"));

        // 语感样本锚点写入、去重、动态匹配与防出戏开关。
        assert!(v.ooc_retry_enabled);
        v.change("ooc-retry-toggle", 0, "").unwrap();
        assert!(!v.ooc_retry_enabled);
        assert!(v.add_voice_sample("今天加班好累", "又熬夜啦|||快去洗个澡歇会儿"));
        assert!(!v.add_voice_sample("今天加班好累", "又熬夜啦|||快去洗个澡歇会儿"));
        assert!(v.add_voice_sample("想吃砂锅粥了", "走呀，老地方等你"));
        let hits = v.match_voice_samples("今晚加班好困", 1);
        assert_eq!(hits.len(), 1);
        assert!(hits[0].1.contains("歇会儿"));
        v.change("voice-clear", 0, "").unwrap();
        assert!(v.voice_samples.is_empty());
    }

    #[test]
    fn assistant_suggest_fields_round_trip_and_default() {
        let mut v = Vault::empty("person-p17");
        assert!(!v.assistant_suggest);
        assert!(v.assistant_suggest_next_day.is_none());
        let mut legacy_json = serde_json::to_value(&v).unwrap();
        let obj = legacy_json.as_object_mut().unwrap();
        obj.remove("assistant_suggest");
        obj.remove("assistant_suggest_next_day");
        let legacy: Vault = serde_json::from_value(legacy_json).unwrap();
        assert!(!legacy.assistant_suggest);
        assert!(legacy.assistant_suggest_next_day.is_none());

        v.assistant_suggest = true;
        v.assistant_suggest_next_day = Some("2027-01-06".into());
        let encoded = serde_json::to_value(&v).unwrap();
        let decoded: Vault = serde_json::from_value(encoded).unwrap();
        assert!(decoded.assistant_suggest);
        assert_eq!(decoded.assistant_suggest_next_day.as_deref(), Some("2027-01-06"));
    }
}
