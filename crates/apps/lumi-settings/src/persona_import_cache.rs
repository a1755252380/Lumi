//! 聊天记录导入断点缓存：将已确认并脱敏的中间分析状态落盘到 `config/cache/persona_imports/`，
//! 支持关闭弹窗后切换模型继续，以及重启软件后恢复。绝不保存 API 密钥或未筛选的原始聊天文件。

use super::depth::{Checkpoint, Partition};
use lumi_core::persona::Persona;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct CachedImportTask {
    pub id: String,
    pub name: String,
    pub relation: String,
    pub description: String,
    pub updated_at: u64,
    pub updated_label: String,
    /// "analysis" | "scenes"
    pub phase: String,
    pub done_steps: usize,
    pub total_steps: usize,
    pub failed_stage: String,
    /// "extract" | "merge" | "synth" | "blind" | "scenes" | ""
    pub failed_kind: String,
    pub failed_batch: Option<usize>,
    pub can_split_batch: bool,
    pub last_error: String,
    pub last_model: String,
    pub partition: Option<Partition>,
    pub checkpoint: Checkpoint,
    pub draft: Option<Persona>,
    pub report: String,
    pub voice_samples_json: String,
    pub evidence: Vec<String>,
    pub used_count: usize,
    pub reference: String,
}

fn cache_dir() -> PathBuf {
    lumi_core::config::AppConfig::data_dir()
        .join("cache")
        .join("persona_imports")
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn task_path(id: &str) -> Option<PathBuf> {
    valid_id(id).then(|| cache_dir().join(format!("{id}.json")))
}

pub(crate) fn new_task_id() -> String {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    format!("imp_{ms}")
}

pub(crate) fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub(crate) fn format_now_label() -> String {
    chrono::Local::now().format("%m-%d %H:%M").to_string()
}

pub(crate) fn load(id: &str) -> Option<CachedImportTask> {
    let path = task_path(id)?;
    let raw = std::fs::read_to_string(path).ok()?;
    let mut task: CachedImportTask = serde_json::from_str(&raw).ok()?;
    if !valid_id(&task.id) {
        task.id = id.to_owned();
    }
    Some(task)
}

pub(crate) fn load_all() -> Vec<CachedImportTask> {
    let dir = cache_dir();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut tasks = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        if let Some(task) = read_task_file(&path) {
            tasks.push(task);
        }
    }
    tasks.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| a.id.cmp(&b.id)));
    tasks
}

fn read_task_file(path: &Path) -> Option<CachedImportTask> {
    let raw = std::fs::read_to_string(path).ok()?;
    let mut task: CachedImportTask = serde_json::from_str(&raw).ok()?;
    if !valid_id(&task.id) {
        let stem = path.file_stem()?.to_str()?;
        if !valid_id(stem) {
            return None;
        }
        task.id = stem.to_owned();
    }
    Some(task)
}

pub(crate) fn save(task: &CachedImportTask) -> Result<(), String> {
    let path = task_path(&task.id).ok_or("无效的导入缓存标识")?;
    let dir = cache_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建导入缓存目录：{e}"))?;
    let payload = serde_json::to_string_pretty(task).map_err(|e| format!("序列化缓存失败：{e}"))?;
    let tmp = dir.join(format!("{}.tmp", task.id));
    std::fs::write(&tmp, payload).map_err(|e| format!("写入导入缓存失败：{e}"))?;
    if path.exists() {
        let _ = std::fs::remove_file(&path);
    }
    std::fs::rename(&tmp, &path).map_err(|e| format!("保存导入缓存失败：{e}"))
}

pub(crate) fn remove(id: &str) {
    if let Some(path) = task_path(id) {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_save_load_and_remove_roundtrip() {
        let tid = format!("imp_test_{}", now_secs());
        let task = CachedImportTask {
            id: tid.clone(),
            name: "测试对象".into(),
            phase: "analysis".into(),
            done_steps: 2,
            total_steps: 5,
            failed_stage: "第 3 / 5 批".into(),
            failed_kind: "extract".into(),
            failed_batch: Some(2),
            can_split_batch: true,
            last_error: "请求超时".into(),
            ..Default::default()
        };
        save(&task).expect("save cache");
        let loaded = load(&tid).expect("load cache");
        assert_eq!(loaded.name, "测试对象");
        assert_eq!(loaded.done_steps, 2);
        assert_eq!(loaded.failed_batch, Some(2));
        remove(&tid);
        assert!(load(&tid).is_none());
    }
}
