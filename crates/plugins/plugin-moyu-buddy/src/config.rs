//! 摸鱼搭子配置与警戒区 ROI 持久化模块。

use std::{fs, io, path::Path};

use lumi_sdk::PluginConfig;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// 归一化警戒区坐标 `[x1, y1, x2, y2]`，范围 `0.0..=1.0`。
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
pub struct NormalizedRoi {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
}

impl Default for NormalizedRoi {
    fn default() -> Self {
        Self {
            x1: 0.0,
            y1: 0.0,
            x2: 1.0,
            y2: 1.0,
        }
    }
}

impl NormalizedRoi {
    pub fn clamped(self) -> Self {
        let x1 = self.x1.clamp(0.0, 1.0);
        let y1 = self.y1.clamp(0.0, 1.0);
        let x2 = self.x2.clamp(0.0, 1.0);
        let y2 = self.y2.clamp(0.0, 1.0);
        if x2 <= x1 + 0.02 || y2 <= y1 + 0.02 {
            Self::default()
        } else {
            Self { x1, y1, x2, y2 }
        }
    }

    pub fn is_full_frame(self) -> bool {
        let r = self.clamped();
        r.x1 <= 0.02 && r.y1 <= 0.02 && r.x2 >= 0.98 && r.y2 >= 0.98
    }

    pub fn to_pixels(self, width: u32, height: u32) -> (u32, u32, u32, u32) {
        let r = self.clamped();
        let w = width.max(1);
        let h = height.max(1);
        let x1 = ((r.x1 * w as f32).floor() as u32).min(w - 1);
        let y1 = ((r.y1 * h as f32).floor() as u32).min(h - 1);
        let x2 = ((r.x2 * w as f32).ceil() as u32).clamp(x1 + 1, w);
        let y2 = ((r.y2 * h as f32).ceil() as u32).clamp(y1 + 1, h);
        (x1, y1, x2, y2)
    }

    pub fn load(data_dir: Option<&Path>) -> Self {
        let Some(dir) = data_dir else {
            return Self::default();
        };
        let path = dir.join("roi.json");
        fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Self>(&raw).ok())
            .map(Self::clamped)
            .unwrap_or_default()
    }

    pub fn save(self, data_dir: Option<&Path>) -> io::Result<()> {
        let Some(dir) = data_dir else {
            return Ok(());
        };
        fs::create_dir_all(dir)?;
        let raw = serde_json::to_string_pretty(&self.clamped())?;
        fs::write(dir.join("roi.json"), raw)
    }
}

fn de_u32_lenient<'de, D>(deserializer: D) -> Result<u32, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Value::deserialize(deserializer)?;
    match val {
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                Ok(u.min(u32::MAX as u64) as u32)
            } else if let Some(f) = n.as_f64() {
                if f.is_finite() && f >= 0.0 {
                    Ok(f.round().min(u32::MAX as f64) as u32)
                } else {
                    Err(serde::de::Error::custom("invalid negative number"))
                }
            } else {
                Err(serde::de::Error::custom("invalid integer"))
            }
        }
        _ => Err(serde::de::Error::custom("expected number")),
    }
}

fn de_f32_lenient<'de, D>(deserializer: D) -> Result<f32, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Value::deserialize(deserializer)?;
    match val {
        Value::Number(n) => n
            .as_f64()
            .map(|f| f as f32)
            .ok_or_else(|| serde::de::Error::custom("invalid float")),
        _ => Err(serde::de::Error::custom("expected float")),
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct MoyuConfig {
    pub enabled: bool,
    pub identity_enabled: bool,
    pub archive_enabled: bool,
    pub dry_run: bool,
    pub only_when_moyu_running: bool,
    #[serde(deserialize_with = "de_u32_lenient")]
    pub camera_index: u32,
    pub trigger_rule: String,
    #[serde(deserialize_with = "de_u32_lenient")]
    pub max_allowed_people: u32,
    #[serde(deserialize_with = "de_f32_lenient")]
    pub score_threshold: f32,
    #[serde(deserialize_with = "de_u32_lenient")]
    pub confirm_frames: u32,
    pub moyu_keywords: String,
    pub moyu_action: String,
    pub force_kill_on_close: bool,
    pub reopen_closed_on_restore: bool,
    pub mute_system_audio: bool,
    pub work_keywords: String,
    pub fallback_app_path: String,
    pub fallback_app_args: String,
    pub fallback_url: String,
    #[serde(deserialize_with = "de_u32_lenient")]
    pub cooldown_sec: u32,
    pub auto_restore: bool,
    pub instant_work_face: bool,
    pub enable_global_hotkeys: bool,
}

impl Default for MoyuConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            identity_enabled: false,
            archive_enabled: false,
            dry_run: false,
            only_when_moyu_running: false,
            camera_index: 0,
            trigger_rule: "roi_or_count".into(),
            max_allowed_people: 2,
            score_threshold: 0.65,
            confirm_frames: 2,
            moyu_keywords: "douyin.exe, 抖音, bilibili, 哔哩哔哩, Steam".into(),
            moyu_action: "hide".into(),
            force_kill_on_close: true,
            reopen_closed_on_restore: false,
            mute_system_audio: true,
            work_keywords: "chrome.exe, Google Chrome, Code.exe, WPS, EXCEL.EXE, WINWORD.EXE"
                .into(),
            fallback_app_path: r"C:\Program Files\Google\Chrome\Application\chrome.exe".into(),
            fallback_app_args: "--start-maximized".into(),
            fallback_url: String::new(),
            cooldown_sec: 4,
            auto_restore: false,
            instant_work_face: false,
            enable_global_hotkeys: true,
        }
    }
}

impl MoyuConfig {
    pub fn from_plugin_config(payload: &PluginConfig) -> io::Result<Self> {
        let mut cfg: Self = serde_json::from_value(Value::Object(payload.values.clone()))
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        cfg.sanitize();
        Ok(cfg)
    }

    pub fn sanitize(&mut self) {
        self.max_allowed_people = self.max_allowed_people.clamp(1, 6);
        self.score_threshold = self.score_threshold.clamp(0.35, 0.95);
        self.confirm_frames = self.confirm_frames.clamp(1, 6);
        self.cooldown_sec = self.cooldown_sec.clamp(1, 30);
        if !matches!(
            self.trigger_rule.as_str(),
            "roi_or_count" | "count_only" | "any_person"
        ) {
            self.trigger_rule = "roi_or_count".into();
        }
        if !matches!(self.moyu_action.as_str(), "hide" | "minimize" | "close") {
            self.moyu_action = "hide".into();
        }
    }

    pub fn moyu_keyword_list(&self) -> Vec<String> {
        split_keywords(&self.moyu_keywords)
    }

    pub fn work_keyword_list(&self) -> Vec<String> {
        split_keywords(&self.work_keywords)
    }

    pub fn fallback_args_list(&self) -> Vec<String> {
        self.fallback_app_args
            .split_whitespace()
            .map(ToOwned::to_owned)
            .collect()
    }

    pub fn action_label(&self) -> &'static str {
        match self.moyu_action.as_str() {
            "close" => "直接关闭",
            "minimize" => "最小化",
            _ => "无痕隐身",
        }
    }
}

fn split_keywords(raw: &str) -> Vec<String> {
    raw.split([',', '，', ';', '；', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_lowercase())
        .collect()
}
