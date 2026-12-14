use std::io;
use lumi_sdk::PluginConfig;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NetGuardConfig {
    pub default_allow_minutes: u32,
    pub auto_check_github: bool,
    pub check_interval_hours: u32,
    pub block_inbound_too: bool,
    pub auto_relock_on_start: bool,
    pub alert_on_blocked_request: bool,
    pub rule_group_name: String,
}

impl Default for NetGuardConfig {
    fn default() -> Self {
        Self {
            default_allow_minutes: 5,
            auto_check_github: true,
            check_interval_hours: 6,
            block_inbound_too: false,
            auto_relock_on_start: true,
            alert_on_blocked_request: true,
            rule_group_name: "Lumi-NetGuard".to_string(),
        }
    }
}

impl NetGuardConfig {
    /// 解析宿主下发的配置，并对 slider 可能产生的浮点数做取整归一化
    pub fn from_plugin_config(cfg: &PluginConfig) -> io::Result<Self> {
        let mut map = cfg.values.clone();
        normalize_int_field(&mut map, "default_allow_minutes", 1, 30);
        normalize_int_field(&mut map, "check_interval_hours", 1, 24);

        let mut parsed: Self = serde_json::from_value(Value::Object(map))
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, format!("配置解析失败: {e}")))?;

        if parsed.rule_group_name.trim().is_empty() {
            parsed.rule_group_name = "Lumi-NetGuard".to_string();
        }
        parsed.default_allow_minutes = parsed.default_allow_minutes.clamp(1, 30);
        parsed.check_interval_hours = parsed.check_interval_hours.clamp(1, 24);
        Ok(parsed)
    }
}

fn normalize_int_field(
    map: &mut serde_json::Map<String, Value>,
    key: &str,
    min: u64,
    max: u64,
) {
    if let Some(val) = map.get_mut(key) {
        if let Some(f) = val.as_f64() {
            let rounded = f.round().clamp(min as f64, max as f64) as u64;
            *val = Value::from(rounded);
        }
    }
}
