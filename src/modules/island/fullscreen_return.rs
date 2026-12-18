pub const DEFAULT_JSON: &str = r##"{
  "schema_version": 1,
  "id": "fullscreen_return",
  "name": "全屏退出与久玩归来欢迎",
  "trigger_domain": "fullscreen_return",
  "form": "event_pulse",
  "priority": "event",
  "allowed_styles": [
    "playful",
    "balanced"
  ],
  "cooldown_ms": 10000,
  "cases": [
    {
      "name": "long_session_return",
      "when": {
        "signal": "last_fullscreen_secs",
        "op": ">=",
        "value": 1200
      },
      "action": {
        "expression": "stretch",
        "gesture": "stretch",
        "fx": "sigh",
        "duration_ms": 2600,
        "bubbles": [
          "打完啦~",
          "歇歇眼睛吧"
        ]
      }
    },
    {
      "name": "short_session_return",
      "when": {
        "signal": "last_fullscreen_secs",
        "op": ">=",
        "value": 120
      },
      "action": {
        "expression": "happy",
        "gesture": "wave",
        "fx": "sparkle",
        "duration_ms": 1800,
        "bubbles": [
          "欢迎回来~"
        ]
      }
    }
  ]
}"##;

// 全屏退出与久玩归来欢迎事件线 (`event_pulse`)。
// 对应配置: `fullscreen_return.timeline.json`

use lumi_core::config::RobotCompanionStyle;

use super::timeline_registry::{IslandTimeline, TimelineContext, TimelineDirective};

const LONG_FULLSCREEN_SECS: u32 = 20 * 60;
const SHORT_FULLSCREEN_SECS: u32 = 120;
const COOLDOWN_MS: u64 = 10_000;

#[derive(Default)]
pub(crate) struct FullscreenReturnController {
    cooldown_left_ms: u64,
    long_toggle: bool,
}

impl IslandTimeline for FullscreenReturnController {
    fn id(&self) -> &'static str {
        "fullscreen_return"
    }

    fn trigger_domain(&self) -> &'static str {
        "fullscreen_return"
    }

    fn tick(&mut self, dt_ms: u64, ctx: &TimelineContext) -> Option<TimelineDirective> {
        self.cooldown_left_ms = self.cooldown_left_ms.saturating_sub(dt_ms);

        if ctx.companion_style == RobotCompanionStyle::Quiet || ctx.dnd_enabled {
            return None;
        }

        let secs = ctx.last_fullscreen_secs?;
        if self.cooldown_left_ms > 0 {
            return None;
        }

        if secs >= LONG_FULLSCREEN_SECS {
            self.cooldown_left_ms = COOLDOWN_MS;
            self.long_toggle = !self.long_toggle;
            let text = if self.long_toggle { "打完啦~" } else { "歇歇眼睛吧" };
            Some(
                TimelineDirective::from_stage("stretch", "event", Some(2_600))
                    .with_intent(lumi_island::BubbleIntent::FullscreenReturn, text),
            )
        } else if secs >= SHORT_FULLSCREEN_SECS {
            self.cooldown_left_ms = COOLDOWN_MS;
            Some(
                TimelineDirective::from_stage("happy", "event", Some(1_800))
                    .with_intent(lumi_island::BubbleIntent::FullscreenReturn, "欢迎回来~"),
            )
        } else {
            None
        }
    }
}
