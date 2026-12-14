use std::fs;
use std::io;
use std::path::PathBuf;

use lumi_sdk::PluginConfig;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 与设置中心的枚举选项一致，旧配置默认等待桌面可见。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LoginMode {
    #[default]
    #[serde(rename = "解锁后启动")]
    AfterUnlock,
    #[serde(rename = "静默预启动")]
    Silent,
}

/// 扩展中心下发的插件设置
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StartupSettings {
    pub parallelism: usize,
    pub stage_gap: u64,
    pub wait_timeout: u64,
    pub retries: usize,
    pub adaptive: bool,
    pub enabled: bool,
    pub login_mode: LoginMode,
    pub auto_backup: bool,
    pub splash_enabled: bool,
    pub multi_monitor_sync: bool,
    pub theme_preset: String,
    pub sound_enabled: bool,
    pub sound_volume: f64,
    pub night_quiet_mode: bool,
    pub splash_timeout_secs: u64,
    pub auto_repress: bool,
}

impl Default for StartupSettings {
    fn default() -> Self {
        Self {
            parallelism: 1,
            stage_gap: 0,
            wait_timeout: 30,
            retries: 1,
            adaptive: false,
            enabled: true,
            login_mode: LoginMode::default(),
            auto_backup: true,
            splash_enabled: true,
            multi_monitor_sync: true,
            theme_preset: "cyan".to_string(),
            sound_enabled: true,
            sound_volume: 0.7,
            night_quiet_mode: true,
            splash_timeout_secs: 10,
            auto_repress: true,
        }
    }
}

impl StartupSettings {
    /// 解析来自宿主的 PluginConfig，并对滑块/整数字段做浮点归一化
    pub fn from_plugin_config(cfg: &PluginConfig) -> io::Result<Self> {
        let mut map = cfg.values.clone();
        for (k, min, max) in [
            ("parallelism", 1, 6),
            ("stage_gap", 0, 60),
            ("wait_timeout", 3, 180),
            ("retries", 0, 3),
        ] {
            if let Some(n) = map.get(k).and_then(Value::as_f64) {
                map.insert(k.into(), Value::from((n.round() as u64).clamp(min, max)));
            }
        }
        // 规范提示：滑块或数字控件保存后可能为浮点数（如 10.0），反序列化为 u64 前做取整归一化
        if let Some(Value::Number(n)) = map.get("splash_timeout_secs") {
            if let Some(f) = n.as_f64() {
                map.insert(
                    "splash_timeout_secs".to_string(),
                    Value::from(f.round().clamp(3.0, 30.0) as u64),
                );
            }
        }
        serde_json::from_value(Value::Object(map))
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    pub fn effective_volume(&self) -> f32 {
        if !self.sound_enabled {
            return 0.0;
        }
        let base = self.sound_volume.clamp(0.0, 1.0) as f32;
        if self.night_quiet_mode && is_night_hours() {
            base * 0.2
        } else {
            base
        }
    }
}

fn is_night_hours() -> bool {
    use chrono::Timelike;
    let hour = chrono::Local::now().hour();
    hour < 7
}

/// 启动项来源
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntrySource {
    HkcuRun,
    HklmRun,
    StartupFolder,
    Manual,
}

impl EntrySource {
    pub fn label(&self) -> &'static str {
        match self {
            Self::HkcuRun => "HKCU\\Run",
            Self::HklmRun => "HKLM\\Run",
            Self::Manual => "手动添加",
            Self::StartupFolder => "启动文件夹",
        }
    }
}

/// 分层风险与保护级别
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RiskTier {
    /// 系统核心与底层驱动（默认锁定禁止接管）
    ProtectedSystem,
    /// 外设伴侣（默认不勾选，可按需延后）
    Peripheral,
    /// 常规桌面应用（核心接管对象）
    Application,
}

/// 调度推进条件
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LaunchCondition {
    /// 固定延迟 N 秒
    FixedDelay,
    /// 等待上一进程成功创建后再启动
    ProcessReady,
    /// 等待网络连通后再启动
    NetworkReady,
}

impl LaunchCondition {
    pub fn label(&self) -> &'static str {
        match self {
            Self::FixedDelay => "固定延迟",
            Self::ProcessReady => "上一进程就绪",
            Self::NetworkReady => "等待网络连通",
        }
    }
}

/// 默认值不写入，保持旧版 SHA-256 快照序列化结果不变。
#[derive(Default, Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Rules {
    pub network: bool,
    pub idle: bool,
    pub previous: bool,
    pub any: bool,
    pub dependencies: Vec<String>,
}
impl Rules {
    pub fn empty(&self) -> bool {
        self == &Self::default()
    }
    pub fn passes(&self, states: &[bool]) -> bool {
        states.is_empty()
            || if self.any {
                states.iter().any(|v| *v)
            } else {
                states.iter().all(|v| *v)
            }
    }
}
/// 单条开机启动队列配置
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueItem {
    pub id: String,
    pub reg_name: String,
    pub display_name: String,
    pub publisher: String,
    pub source: EntrySource,
    pub tier: RiskTier,
    pub command: String,
    pub args: Vec<String>,
    pub delay_secs: u32,
    pub condition: LaunchCondition,
    /// 是否由 Lumi 接管（true 时系统侧通过 StartupApproved 软禁用）
    pub managed: bool,
    /// 接管前系统原始是否启用，用于取消接管/卸载时还原
    pub was_system_enabled: bool,
    /// 仅供管理器展示，清理前必须重新核实路径。
    #[serde(skip)]
    pub missing: bool,
    #[serde(default)]
    pub stage: u8,
    /// 各场景独立排除，不改变 Windows 接管状态。旧数据默认在全部场景运行。
    #[serde(default)]
    pub excluded: u8,
    /// None 为旧版布尔记录，空数组代表原值不存在。
    #[serde(default)]
    pub original: Option<Vec<u8>>,
    pub launch_minimized: bool,
    #[serde(default, skip_serializing_if = "Rules::empty")]
    pub rules: Rules,
    #[serde(skip)]
    pub probes: Vec<String>,
}

impl QueueItem {
    pub fn rule_label(&self) -> &'static str {
        if self.rules.empty() {
            self.condition.label()
        } else if self.rules.any {
            "任一满足"
        } else {
            "全部满足"
        }
    }
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StartupQueueFile {
    #[serde(default)]
    pub scene: u8,
    pub items: Vec<QueueItem>,
}

pub const SCENES: [&str; 5] = ["日常", "工作", "游戏", "节能", "自定义"];
impl StartupQueueFile {
    pub fn selected(&self) -> Vec<QueueItem> {
        self.items
            .iter()
            .filter(|i| i.managed && i.excluded & (1 << self.scene) == 0)
            .cloned()
            .collect()
    }
    /// 依赖必须位于当前项之前，避免并行工作线程互等。跨场景略过的项仍可由用户自行启动。
    pub fn validate_order(&self) -> io::Result<()> {
        let mut seen = std::collections::HashSet::new();
        for i in &self.items {
            for id in &i.rules.dependencies {
                if !seen.contains(id) {
                    return Err(io::Error::other(format!(
                        "{} 的依赖必须排在它之前",
                        i.display_name
                    )));
                }
            }
            seen.insert(i.id.clone());
        }
        Ok(())
    }
    pub fn validate(&self) -> io::Result<()> {
        let mut ids = std::collections::HashSet::new();
        if self.scene as usize >= SCENES.len()
            || self.items.iter().any(|i| {
                !ids.insert(i.id.to_lowercase())
                    || i.rules.dependencies.len() > 64
                    || i.rules.dependencies.contains(&i.id)
                    || i.stage >= 5
                    || i.delay_secs > 300
                    || i.excluded >= 32
                    || i.reg_name.contains(['\r', '\n', '\0'])
                    || i.original
                        .as_ref()
                        .is_some_and(|r| !r.is_empty() && r.len() != 12)
            })
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "队列字段无效或重复",
            ));
        }
        Ok(())
    }
}
const QUEUE_FILE_NAME: &str = "startup_queue.json";

/// 通过 lumi_sdk::storage 获取队列文件落盘路径（严禁硬编码 %APPDATA%）
pub fn queue_file_path() -> io::Result<PathBuf> {
    let dir = lumi_sdk::storage::data_dir()?;
    Ok(dir.join(QUEUE_FILE_NAME))
}

pub fn load_queue() -> io::Result<StartupQueueFile> {
    let path = queue_file_path()?;
    if !path.try_exists()? {
        return Ok(Default::default());
    }
    let q: StartupQueueFile = serde_json::from_slice(&fs::read(path)?)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "队列已损坏，请恢复快照"))?;
    q.validate()?;
    Ok(q)
}

pub fn save_queue(queue: &StartupQueueFile) -> io::Result<()> {
    queue.validate()?;
    lumi_sdk::storage::atomic_write(&queue_file_path()?, &serde_json::to_vec_pretty(queue)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Map;

    #[test]
    fn config_slider_float_normalization() {
        let mut values = Map::new();
        values.insert("splash_timeout_secs".to_string(), Value::from(14.6));
        values.insert("sound_volume".to_string(), Value::from(0.85));
        let cfg = PluginConfig {
            schema_version: 1,
            revision: 2,
            values,
        };
        let parsed = StartupSettings::from_plugin_config(&cfg).unwrap();
        assert_eq!(parsed.splash_timeout_secs, 15);
        assert!((parsed.sound_volume - 0.85).abs() < 1e-6);
    }

    #[test]
    fn config_timeout_is_clamped() {
        let mut values = Map::new();
        values.insert("splash_timeout_secs".to_string(), Value::from(999.0));
        let cfg = PluginConfig {
            schema_version: 1,
            revision: 3,
            values,
        };
        let parsed = StartupSettings::from_plugin_config(&cfg).unwrap();
        assert_eq!(parsed.splash_timeout_secs, 30);
    }
}
