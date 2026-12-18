pub const DEFAULT_JSON: &str = r##"{
  "schema_version": 1,
  "id": "volume_extreme",
  "name": "音量静音与过大提醒",
  "trigger_domain": "volume",
  "form": "event_pulse",
  "priority": "event",
  "allowed_styles": [
    "playful",
    "balanced"
  ],
  "cooldown_ms": 4000,
  "cases": [
    {
      "name": "volume_muted",
      "when": {
        "signal": "volume_edge",
        "op": "==",
        "value": "muted"
      },
      "action": {
        "expression": "muted",
        "gesture": "cover",
        "fx": "none",
        "duration_ms": 2000,
        "bubbles": [
          "嘘——"
        ]
      }
    },
    {
      "name": "volume_too_loud",
      "when": {
        "signal": "volume_edge",
        "op": "==",
        "value": "too_loud"
      },
      "action": {
        "expression": "annoyed",
        "gesture": "cover",
        "fx": "sweat",
        "duration_ms": 2000,
        "bubbles": [
          "好大声!",
          "震耳欲聋"
        ]
      }
    }
  ]
}"##;

// 音量静音与过大提醒事件线 (`event_pulse`)。
// 对应配置: `volume_extreme.timeline.json`

use lumi_core::config::RobotCompanionStyle;

use super::timeline_registry::{IslandTimeline, TimelineContext, TimelineDirective, VolumeEdge};

const COOLDOWN_MS: u64 = 4_000;

#[derive(Default)]
pub(crate) struct VolumeExtremeController {
    cooldown_left_ms: u64,
    loud_toggle: bool,
}

impl IslandTimeline for VolumeExtremeController {
    fn id(&self) -> &'static str {
        "volume_extreme"
    }

    fn trigger_domain(&self) -> &'static str {
        "volume"
    }

    fn tick(&mut self, dt_ms: u64, ctx: &TimelineContext) -> Option<TimelineDirective> {
        self.cooldown_left_ms = self.cooldown_left_ms.saturating_sub(dt_ms);

        if ctx.companion_style == RobotCompanionStyle::Quiet
            || ctx.dnd_enabled
            || ctx.foreground_fullscreen
        {
            return None;
        }

        let edge = ctx.volume_edge?;
        if self.cooldown_left_ms > 0 {
            return None;
        }
        self.cooldown_left_ms = COOLDOWN_MS;

        match edge {
            VolumeEdge::Muted => Some(
                TimelineDirective::from_stage("muted", "event", Some(2_000))
                    .with_intent(lumi_island::BubbleIntent::VolumeMuted, "嘘——"),
            ),
            VolumeEdge::TooLoud => {
                self.loud_toggle = !self.loud_toggle;
                let text = if self.loud_toggle { "好大声!" } else { "震耳欲聋" };
                Some(
                    TimelineDirective::from_stage("annoyed", "event", Some(2_000))
                        .with_intent(lumi_island::BubbleIntent::VolumeLoud, text),
                )
            }
        }
    }
}
