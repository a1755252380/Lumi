use serde::Deserialize;
use super::timeline_registry::{IslandTimeline, TimelineContext, TimelineDirective};

/// 导入脚本会自动将此常量替换为最新的 system_auth.json 内联内容
pub const DEFAULT_JSON: &str = r##"{
  "version": "2.0",
  "id": "system_auth",
  "name": "系统认证与权限核验",
  "category": "event_timeline",
  "trigger_domain": "system_auth",
  "auto_random": false,
  "timing": {
    "scan_slow_ms": 4000
  },
  "stages": {
    "prompting": {
      "expression": "Shield",
      "gesture": "Raise",
      "fx": "alert_blue",
      "priority": "Alert",
      "duration_ms": null
    },
    "scanning": {
      "expression": "Scanning",
      "gesture": "None",
      "fx": "scan_line",
      "priority": "Alert",
      "duration_ms": null
    },
    "scanning_slow": {
      "expression": "Thinking",
      "gesture": "ChinRest",
      "fx": "scan_line",
      "priority": "Alert",
      "duration_ms": null
    },
    "success": {
      "expression": "Done",
      "gesture": "ThumbsUp",
      "fx": "check_green",
      "priority": "Alert",
      "duration_ms": 1200
    },
    "failed": {
      "expression": "Error",
      "gesture": "Shrug",
      "fx": "error_red",
      "priority": "Alert",
      "duration_ms": 1000
    },
    "canceled": {
      "expression": "Sad",
      "gesture": "Wipe",
      "fx": "sigh",
      "priority": "Event",
      "duration_ms": 800
    }
  }
}"##;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SystemAuthStatus {
    #[default]
    None,
    Prompting,
    Scanning,
    Success,
    Failed,
    Canceled,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AuthTimingConfig {
    pub scan_slow_ms: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AuthStageConfig {
    pub expression: String,
    pub gesture: String,
    pub fx: String,
    pub priority: String,
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AuthStagesConfig {
    pub prompting: AuthStageConfig,
    pub scanning: AuthStageConfig,
    pub scanning_slow: AuthStageConfig,
    pub success: AuthStageConfig,
    pub failed: AuthStageConfig,
    pub canceled: AuthStageConfig,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SystemAuthConfig {
    pub version: String,
    pub id: String,
    pub name: String,
    pub category: String,
    pub trigger_domain: String,
    pub auto_random: bool,
    pub timing: AuthTimingConfig,
    pub stages: AuthStagesConfig,
}

impl SystemAuthConfig {
    pub fn load_embedded() -> Self {
        serde_json::from_str(DEFAULT_JSON)
            .expect("embedded system_auth DEFAULT_JSON must be valid")
    }
}

pub struct SystemAuthController {
    config: SystemAuthConfig,
    status: SystemAuthStatus,
    elapsed_ms: u64,
    result_remaining_ms: u64,
}

impl Default for SystemAuthController {
    fn default() -> Self {
        Self {
            config: SystemAuthConfig::load_embedded(),
            status: SystemAuthStatus::None,
            elapsed_ms: 0,
            result_remaining_ms: 0,
        }
    }
}

impl SystemAuthController {
    pub fn set_status(&mut self, status: SystemAuthStatus) {
        if self.status == status
            && matches!(status, SystemAuthStatus::Prompting | SystemAuthStatus::Scanning)
        {
            return;
        }
        self.status = status;
        self.elapsed_ms = 0;
        self.result_remaining_ms = match status {
            SystemAuthStatus::Success => self.config.stages.success.duration_ms.unwrap_or(1200),
            SystemAuthStatus::Failed => self.config.stages.failed.duration_ms.unwrap_or(1000),
            SystemAuthStatus::Canceled => self.config.stages.canceled.duration_ms.unwrap_or(800),
            SystemAuthStatus::None | SystemAuthStatus::Prompting | SystemAuthStatus::Scanning => 0,
        };
    }

    pub fn tick_status(&mut self, dt_ms: u64) -> Option<&AuthStageConfig> {
        match self.status {
            SystemAuthStatus::None => None,
            SystemAuthStatus::Prompting => {
                self.elapsed_ms = self.elapsed_ms.saturating_add(dt_ms);
                Some(&self.config.stages.prompting)
            }
            SystemAuthStatus::Scanning => {
                self.elapsed_ms = self.elapsed_ms.saturating_add(dt_ms);
                if self.elapsed_ms >= self.config.timing.scan_slow_ms {
                    Some(&self.config.stages.scanning_slow)
                } else {
                    Some(&self.config.stages.scanning)
                }
            }
            SystemAuthStatus::Success | SystemAuthStatus::Failed | SystemAuthStatus::Canceled => {
                if self.result_remaining_ms == 0 {
                    self.status = SystemAuthStatus::None;
                    return None;
                }
                self.result_remaining_ms = self.result_remaining_ms.saturating_sub(dt_ms);
                let stage = match self.status {
                    SystemAuthStatus::Success => &self.config.stages.success,
                    SystemAuthStatus::Failed => &self.config.stages.failed,
                    SystemAuthStatus::Canceled => &self.config.stages.canceled,
                    _ => unreachable!(),
                };
                if self.result_remaining_ms == 0 {
                    self.status = SystemAuthStatus::None;
                }
                Some(stage)
            }
        }
    }
}

impl IslandTimeline for SystemAuthController {
    fn id(&self) -> &'static str {
        "system_auth"
    }

    fn trigger_domain(&self) -> &'static str {
        "system_auth"
    }

    fn auto_random(&self) -> bool {
        false
    }

    fn tick(&mut self, dt_ms: u64, ctx: &TimelineContext) -> Option<TimelineDirective> {
        // 按需同步 TimelineContext 中的系统认证状态（若字段名不同，仅调整此处映射）
        if let Some(next) = ctx.auth_status {
            self.set_status(next);
        }

        let stage = self.tick_status(dt_ms)?;
        Some(
            TimelineDirective::from_stage(&stage.expression, &stage.priority, stage.duration_ms)
                .with_gesture_str(Some(&stage.gesture))
                .with_fx_str(Some(&stage.fx)),
        )
    }
}