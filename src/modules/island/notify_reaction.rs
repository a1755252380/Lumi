pub const DEFAULT_JSON: &str = r##"{
  "schema_version": 1,
  "id": "notify_reaction",
  "name": "通知来源分流与消息轰炸响应",
  "trigger_domain": "notify",
  "form": "event_pulse",
  "priority": "event",
  "allowed_styles": [
    "playful",
    "balanced"
  ],
  "cooldown_ms": 5000,
  "cases": [
    {
      "name": "burst_flood",
      "priority": "interactive",
      "cooldown_ms": 15000,
      "when": {
        "all": [
          {
            "signal": "notify_channel",
            "op": "is_some"
          },
          {
            "signal": "notify_burst_5s",
            "op": ">=",
            "value": 5
          }
        ]
      },
      "action": {
        "expression": "overloaded",
        "gesture": "cover",
        "fx": "sweat",
        "duration_ms": 3000,
        "bubbles": [
          "好吵…",
          "刷屏啦!",
          "信息过载"
        ]
      }
    },
    {
      "name": "work_channel",
      "when": {
        "signal": "notify_channel",
        "op": "==",
        "value": "work"
      },
      "action": {
        "expression": "boss",
        "gesture": "raise",
        "fx": "alert_blue",
        "duration_ms": 1800,
        "bubbles": [
          "工作消息",
          "收到!"
        ]
      }
    },
    {
      "name": "social_channel",
      "when": {
        "signal": "notify_channel",
        "op": "==",
        "value": "social"
      },
      "action": {
        "expression": "peek",
        "gesture": "wave",
        "fx": "sparkle",
        "duration_ms": 1600
      }
    }
  ]
}"##;

// 通知来源分流与消息轰炸响应事件线 (`event_pulse`)。
// 对应配置: `notify_reaction.timeline.json`

use lumi_core::config::RobotCompanionStyle;

use super::timeline_registry::{IslandTimeline, NotifyChannel, TimelineContext, TimelineDirective};

const FLOOD_THRESHOLD: u8 = 5;
const FLOOD_COOLDOWN_MS: u64 = 15_000;
const CHANNEL_COOLDOWN_MS: u64 = 5_000;

#[derive(Default)]
pub(crate) struct NotifyReactionController {
    cooldown_left_ms: u64,
    bubble_idx: usize,
}

impl IslandTimeline for NotifyReactionController {
    fn id(&self) -> &'static str {
        "notify_reaction"
    }

    fn trigger_domain(&self) -> &'static str {
        "notify"
    }

    fn tick(&mut self, dt_ms: u64, ctx: &TimelineContext) -> Option<TimelineDirective> {
        self.cooldown_left_ms = self.cooldown_left_ms.saturating_sub(dt_ms);

        if ctx.companion_style == RobotCompanionStyle::Quiet
            || ctx.dnd_enabled
            || ctx.foreground_fullscreen
        {
            return None;
        }

        let channel = ctx.notify_channel?;
        if self.cooldown_left_ms > 0 {
            return None;
        }

        if ctx.notify_burst_5s >= FLOOD_THRESHOLD {
            self.cooldown_left_ms = FLOOD_COOLDOWN_MS;
            const BUBBLES: [&str; 3] = ["好吵…", "刷屏啦!", "信息过载"];
            let text = BUBBLES[self.bubble_idx % BUBBLES.len()];
            self.bubble_idx = self.bubble_idx.wrapping_add(1);
            return Some(
                TimelineDirective::from_stage("overloaded", "interactive", Some(3_000))
                    .with_intent(lumi_island::BubbleIntent::NotifyFlood, text),
            );
        }

        self.cooldown_left_ms = CHANNEL_COOLDOWN_MS;
        match channel {
            NotifyChannel::Work => {
                let text = if self.bubble_idx & 1 == 0 { "工作消息" } else { "收到!" };
                self.bubble_idx = self.bubble_idx.wrapping_add(1);
                Some(
                    TimelineDirective::from_stage("boss", "event", Some(1_800))
                        .with_intent(lumi_island::BubbleIntent::NotifyGentle, text),
                )
            }
            NotifyChannel::Social => {
                Some(TimelineDirective::from_stage("peek", "event", Some(1_600)))
            }
            NotifyChannel::Other => {
                Some(TimelineDirective::from_stage("notify", "event", Some(1_400)))
            }
        }
    }
}
