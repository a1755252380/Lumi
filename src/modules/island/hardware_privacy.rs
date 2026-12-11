use serde::Deserialize;
use super::timeline_registry::{IslandTimeline, TimelineContext, TimelineDirective};

/// 导入脚本会自动将此常量替换为最新的 hardware_privacy.json 内联内容
pub const DEFAULT_JSON: &str = r##"{
  "version": "2.0",
  "id": "hardware_privacy",
  "name": "摄像头与麦克风隐私守护",
  "category": "event_timeline",
  "trigger_domain": "hardware_privacy",
  "auto_random": false,
  "stages": {
    "camera_ready": {
      "expression": "Shield",
      "gesture": "Wave",
      "fx": "dot_green",
      "priority": "Interactive",
      "duration_ms": 800
    },
    "camera_watching": {
      "expression": "Shield",
      "gesture": "None",
      "fx": "dot_green",
      "priority": "Interactive",
      "duration_ms": null
    },
    "camera_and_mic": {
      "expression": "Shield",
      "gesture": "None",
      "fx": "dot_green_orange",
      "priority": "Interactive",
      "duration_ms": null
    },
    "mic_listening": {
      "expression": "Listening",
      "gesture": "None",
      "fx": "dot_orange",
      "priority": "Event",
      "duration_ms": null
    },
    "camera_off": {
      "expression": "Relieved",
      "gesture": "Wipe",
      "fx": "sigh",
      "priority": "Event",
      "duration_ms": 600
    }
  }
}"##;

#[derive(Debug, Clone, Deserialize)]
pub struct PrivacyStageConfig {
    pub expression: String,
    pub gesture: String,
    pub fx: String,
    pub priority: String,
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PrivacyStagesConfig {
    pub camera_ready: PrivacyStageConfig,
    pub camera_watching: PrivacyStageConfig,
    pub camera_and_mic: PrivacyStageConfig,
    pub mic_listening: PrivacyStageConfig,
    pub camera_off: PrivacyStageConfig,
}

#[derive(Debug, Clone, Deserialize)]
pub struct HardwarePrivacyConfig {
    pub version: String,
    pub id: String,
    pub name: String,
    pub category: String,
    pub trigger_domain: String,
    pub auto_random: bool,
    pub stages: PrivacyStagesConfig,
}

impl HardwarePrivacyConfig {
    pub fn load_embedded() -> Self {
        serde_json::from_str(DEFAULT_JSON)
            .expect("embedded hardware_privacy DEFAULT_JSON must be valid")
    }
}

pub struct HardwarePrivacyController {
    config: HardwarePrivacyConfig,
    prev_camera_on: bool,
    camera_intro_remaining_ms: u64,
    camera_outro_remaining_ms: u64,
}

impl Default for HardwarePrivacyController {
    fn default() -> Self {
        Self {
            config: HardwarePrivacyConfig::load_embedded(),
            prev_camera_on: false,
            camera_intro_remaining_ms: 0,
            camera_outro_remaining_ms: 0,
        }
    }
}

impl HardwarePrivacyController {
    pub fn tick_hardware(
        &mut self,
        dt_ms: u64,
        camera_on: bool,
        mic_on: bool,
    ) -> Option<&PrivacyStageConfig> {
        // 检测摄像头开关边沿，驱动入场与退场过渡
        if camera_on && !self.prev_camera_on {
            self.camera_intro_remaining_ms =
                self.config.stages.camera_ready.duration_ms.unwrap_or(800);
            self.camera_outro_remaining_ms = 0;
        } else if !camera_on && self.prev_camera_on {
            self.camera_intro_remaining_ms = 0;
            self.camera_outro_remaining_ms =
                self.config.stages.camera_off.duration_ms.unwrap_or(600);
        }
        self.prev_camera_on = camera_on;

        if self.camera_intro_remaining_ms > 0 {
            self.camera_intro_remaining_ms = self.camera_intro_remaining_ms.saturating_sub(dt_ms);
        }
        if self.camera_outro_remaining_ms > 0 {
            self.camera_outro_remaining_ms = self.camera_outro_remaining_ms.saturating_sub(dt_ms);
        }

        if camera_on {
            if self.camera_intro_remaining_ms > 0 {
                return Some(&self.config.stages.camera_ready);
            }
            return Some(if mic_on {
                &self.config.stages.camera_and_mic
            } else {
                &self.config.stages.camera_watching
            });
        }

        if self.camera_outro_remaining_ms > 0 {
            return Some(&self.config.stages.camera_off);
        }

        if mic_on {
            return Some(&self.config.stages.mic_listening);
        }

        None
    }
}

impl IslandTimeline for HardwarePrivacyController {
    fn id(&self) -> &'static str {
        "hardware_privacy"
    }

    fn trigger_domain(&self) -> &'static str {
        "hardware_privacy"
    }

    fn auto_random(&self) -> bool {
        false
    }

    fn tick(&mut self, dt_ms: u64, ctx: &TimelineContext) -> Option<TimelineDirective> {
        // 读取 TimelineContext 中的摄像头/麦克风状态（若字段名不同，仅调整此处映射）
        let stage = self.tick_hardware(dt_ms, ctx.camera_on, ctx.mic_on)?;
        Some(
            TimelineDirective::from_stage(&stage.expression, &stage.priority, stage.duration_ms)
                .with_gesture_str(Some(&stage.gesture))
                .with_fx_str(Some(&stage.fx)),
        )
    }
}