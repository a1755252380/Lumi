use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::io;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnlineEngine {
    Google,
    Edge,
    Mymemory,
}

impl Default for OnlineEngine {
    fn default() -> Self {
        Self::Google
    }
}

impl OnlineEngine {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Google => "google",
            Self::Edge => "edge",
            Self::Mymemory => "mymemory",
        }
    }

    pub fn display_label(&self) -> &'static str {
        match self {
            Self::Google => "Google 网页 ▾",
            Self::Edge => "Edge 免费 ▾",
            Self::Mymemory => "MyMemory ▾",
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id {
            "edge" => Self::Edge,
            "mymemory" => Self::Mymemory,
            _ => Self::Google,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenshotStyle {
    Popup,
    Inplace,
}

impl Default for ScreenshotStyle {
    fn default() -> Self {
        Self::Popup
    }
}

/// 离线兜底模型逻辑 ID（保存在 data_dir()/offline_state.json，由 native-panel 与独立窗动态管理）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OfflineModelId {
    None,
    OpusMtInt8,
    Nllb200600mInt8,
}

impl Default for OfflineModelId {
    fn default() -> Self {
        Self::None
    }
}

impl OfflineModelId {
    pub fn dir_name(&self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::OpusMtInt8 => Some("opus-mt-ct2-int8"),
            Self::Nllb200600mInt8 => Some("nllb-200-600m-ct2-int8"),
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::None => "未启用",
            Self::OpusMtInt8 => "Opus-MT (INT8)",
            Self::Nllb200600mInt8 => "NLLB-200-600M (INT8)",
        }
    }

    pub fn from_slug(slug: &str) -> Option<Self> {
        match slug {
            "opus-mt-ct2-int8" | "opus_mt_int8" => Some(Self::OpusMtInt8),
            "nllb-200-600m-ct2-int8" | "nllb_200_600m_int8" => Some(Self::Nllb200600mInt8),
            "none" => Some(Self::None),
            _ => None,
        }
    }
}

/// 默认跟随管理面板，明确指定已安装模型时优先使用。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SnapTranslateConfig {
    pub preferred_offline: OfflineModelId,
    pub default_engine: OnlineEngine,
    pub screenshot_style: ScreenshotStyle,
    pub offline_idle_secs: u64,
    pub debounce_ms: u64,
    pub auto_copy: bool,
    pub ai_fallback_enabled: bool,
}

impl Default for SnapTranslateConfig {
    fn default() -> Self {
        Self {
            preferred_offline: OfflineModelId::None,
            default_engine: OnlineEngine::Google,
            screenshot_style: ScreenshotStyle::Popup,
            offline_idle_secs: 90,
            debounce_ms: 350,
            auto_copy: false,
            ai_fallback_enabled: false,
        }
    }
}

impl SnapTranslateConfig {
    /// 按 Lumi 插件开发规范，对滑块（slider）保存后的浮点值做取整归一化后再反序列化
    pub fn from_config_map(mut map: Map<String, Value>) -> io::Result<Self> {
        // 兼容从 0.1.0 升级时旧 config.json 可能残留的 offline_model 字段
        map.remove("offline_model");

        for key in ["offline_idle_secs", "debounce_ms"] {
            if let Some(val) = map.get_mut(key) {
                if let Some(f) = val.as_f64() {
                    if !f.is_finite() || f < 0.0 {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            format!("invalid numeric value for {key}"),
                        ));
                    }
                    *val = Value::from(f.round() as u64);
                }
            }
        }

        let mut cfg: Self = serde_json::from_value(Value::Object(map))
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;

        cfg.offline_idle_secs = cfg.offline_idle_secs.clamp(60, 300);
        cfg.debounce_ms = cfg.debounce_ms.clamp(200, 800);
        Ok(cfg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn normalizes_slider_floats_and_migrates_legacy_key() {
        let map: Map<String, Value> = serde_json::from_value(json!({
            "default_engine": "edge",
            "screenshot_style": "inplace",
            "offline_model": "opus_mt_int8",
            "offline_idle_secs": 120.0,
            "debounce_ms": 400.0,
            "auto_copy": true,
            "ai_fallback_enabled": false
        }))
        .unwrap();

        let cfg = SnapTranslateConfig::from_config_map(map).unwrap();
        assert_eq!(cfg.default_engine, OnlineEngine::Edge);
        assert_eq!(cfg.screenshot_style, ScreenshotStyle::Inplace);
        assert_eq!(cfg.offline_idle_secs, 120);
        assert_eq!(cfg.debounce_ms, 400);
        assert!(cfg.auto_copy);
        assert!(!cfg.ai_fallback_enabled);
    }
}
