pub const DEFAULT_JSON: &str = r##"{
  "schema_version": 1,
  "id": "high_load_cheer",
  "name": "CPU高负载发烫与应援",
  "trigger_domain": "system_load",
  "form": "multi_stage",
  "priority": "ambient",
  "allowed_styles": [
    "playful",
    "balanced"
  ],
  "cooldown_ms": 300000,
  "metric": {
    "signal": "cpu_load_pct",
    "unit": "sec_over_80"
  },
  "guard": {
    "all": [
      {
        "signal": "cpu_load_pct",
        "op": ">=",
        "value": 80
      },
      {
        "signal": "foreground_fullscreen",
        "op": "==",
        "value": false
      }
    ]
  },
  "stages": [
    {
      "at": 120,
      "once": true,
      "action": {
        "expression": "hot",
        "gesture": "wipe",
        "fx": "steam",
        "duration_ms": 3500,
        "bubbles": [
          "好烫!",
          "火力全开"
        ]
      }
    },
    {
      "at": 300,
      "once": true,
      "action": {
        "expression": "overloaded",
        "gesture": "raise",
        "fx": "sweat",
        "duration_ms": 4000,
        "bubbles": [
          "加油撑住…",
          "CPU冒烟啦"
        ]
      }
    }
  ],
  "exit": {
    "min_reached_at": 120,
    "action": {
      "expression": "relieved",
      "gesture": "wipe",
      "fx": "sigh",
      "duration_ms": 2000,
      "bubbles": [
        "终于凉快了"
      ]
    }
  }
}"##;

// CPU 高负载发烫与应援事件线 (`multi_stage`)。
// 对应配置: `high_load_cheer.timeline.json`

use lumi_core::config::RobotCompanionStyle;

use super::timeline_registry::{IslandTimeline, TimelineContext, TimelineDirective};

const CPU_THRESHOLD: u8 = 80;
const STAGE1_MS: u64 = 120_000;
const STAGE2_MS: u64 = 300_000;
const RESET_GRACE_MS: u64 = 30_000;
const COOLDOWN_MS: u64 = 300_000;

#[derive(Default)]
pub(crate) struct HighLoadCheerController {
    hot_ms: u64,
    cool_ms: u64,
    stage: u8,
    cooldown_left_ms: u64,
}

impl IslandTimeline for HighLoadCheerController {
    fn id(&self) -> &'static str {
        "high_load_cheer"
    }

    fn trigger_domain(&self) -> &'static str {
        "system_load"
    }

    fn tick(&mut self, dt_ms: u64, ctx: &TimelineContext) -> Option<TimelineDirective> {
        self.cooldown_left_ms = self.cooldown_left_ms.saturating_sub(dt_ms);

        if ctx.companion_style == RobotCompanionStyle::Quiet || ctx.dnd_enabled {
            return None;
        }

        if ctx.cpu_load_pct >= CPU_THRESHOLD && !ctx.foreground_fullscreen {
            self.cool_ms = 0;
            self.hot_ms = self.hot_ms.saturating_add(dt_ms);

            if self.cooldown_left_ms > 0 {
                return None;
            }
            if self.hot_ms >= STAGE2_MS && self.stage < 2 {
                self.stage = 2;
                self.cooldown_left_ms = COOLDOWN_MS;
                return Some(
                    TimelineDirective::from_stage("overloaded", "ambient", Some(4_000))
                        .with_intent(lumi_island::BubbleIntent::HighLoadWarm, "加油撑住…"),
                );
            }
            if self.hot_ms >= STAGE1_MS && self.stage < 1 {
                self.stage = 1;
                return Some(
                    TimelineDirective::from_stage("hot", "ambient", Some(3_500))
                        .with_intent(lumi_island::BubbleIntent::HighLoadHot, "好烫!"),
                );
            }
            None
        } else {
            self.cool_ms = self.cool_ms.saturating_add(dt_ms);
            if self.cool_ms >= RESET_GRACE_MS {
                let reached = self.stage > 0;
                self.hot_ms = 0;
                self.cool_ms = 0;
                self.stage = 0;
                if reached && !ctx.foreground_fullscreen {
                    return Some(
                        TimelineDirective::from_stage("relieved", "ambient", Some(2_000))
                            .with_intent(lumi_island::BubbleIntent::HighLoadCool, "终于凉快了"),
                    );
                }
            }
            None
        }
    }
}
