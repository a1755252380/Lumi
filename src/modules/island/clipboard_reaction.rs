pub const DEFAULT_JSON: &str = r##"{
  "schema_version": 1,
  "id": "clipboard_reaction",
  "name": "截图摆Pose与CV连击彩蛋",
  "trigger_domain": "clipboard",
  "form": "event_pulse",
  "priority": "event",
  "allowed_styles": [
    "playful",
    "balanced"
  ],
  "cooldown_ms": 10000,
  "cases": [
    {
      "name": "screenshot_pose",
      "cooldown_ms": 10000,
      "when": {
        "signal": "clipboard_event",
        "op": "==",
        "value": "image"
      },
      "action": {
        "expression": "wink",
        "gesture": "peace",
        "fx": "sparkle",
        "duration_ms": 1600,
        "bubbles": [
          "茄子~",
          "拍到我啦"
        ]
      }
    },
    {
      "name": "cv_engineer_burst",
      "cooldown_ms": 30000,
      "when": {
        "all": [
          {
            "signal": "clipboard_event",
            "op": "==",
            "value": "text"
          },
          {
            "signal": "clipboard_text_burst_4s",
            "op": ">=",
            "value": 3
          }
        ]
      },
      "action": {
        "expression": "smug",
        "gesture": "thumbs_up",
        "fx": "sparkle",
        "duration_ms": 2000,
        "bubbles": [
          "CV大法好",
          "熟练工!"
        ]
      }
    }
  ]
}"##;

// 截图摆Pose与CV连击彩蛋事件线 (`event_pulse`)。
// 对应配置: `clipboard_reaction.timeline.json`

use lumi_core::config::RobotCompanionStyle;

use super::timeline_registry::{ClipboardKind, IslandTimeline, TimelineContext, TimelineDirective};

const POSE_COOLDOWN_MS: u64 = 8_000;
const CV_COOLDOWN_MS: u64 = 15_000;
const CV_BURST_THRESHOLD: u8 = 3;

#[derive(Default)]
pub(crate) struct ClipboardReactionController {
    pose_cooldown_ms: u64,
    cv_cooldown_ms: u64,
    pose_step: usize,
    cv_toggle: bool,
}

impl IslandTimeline for ClipboardReactionController {
    fn id(&self) -> &'static str {
        "clipboard_reaction"
    }

    fn trigger_domain(&self) -> &'static str {
        "clipboard"
    }

    fn tick(&mut self, dt_ms: u64, ctx: &TimelineContext) -> Option<TimelineDirective> {
        self.pose_cooldown_ms = self.pose_cooldown_ms.saturating_sub(dt_ms);
        self.cv_cooldown_ms = self.cv_cooldown_ms.saturating_sub(dt_ms);

        if ctx.companion_style == RobotCompanionStyle::Quiet
            || ctx.dnd_enabled
            || ctx.foreground_fullscreen
        {
            return None;
        }

        match ctx.clipboard_event? {
            ClipboardKind::Image if self.pose_cooldown_ms == 0 => {
                self.pose_cooldown_ms = POSE_COOLDOWN_MS;
                const POSES: [(&str, &str); 3] = [
                    ("wink", "茄子~"),
                    ("shy", "拍到我啦"),
                    ("proud", "抓拍成功"),
                ];
                let (expr, text) = POSES[self.pose_step % POSES.len()];
                self.pose_step = self.pose_step.wrapping_add(1);
                Some(
                    TimelineDirective::from_stage(expr, "event", Some(1_600))
                        .with_intent(lumi_island::BubbleIntent::Screenshot, text),
                )
            }
            ClipboardKind::Text
                if ctx.clipboard_text_burst_4s >= CV_BURST_THRESHOLD
                    && self.cv_cooldown_ms == 0 =>
            {
                self.cv_cooldown_ms = CV_COOLDOWN_MS;
                self.cv_toggle = !self.cv_toggle;
                let text = if self.cv_toggle { "CV大法好" } else { "熟练工!" };
                Some(
                    TimelineDirective::from_stage("smug", "event", Some(2_000))
                        .with_intent(lumi_island::BubbleIntent::ClipboardBurst, text),
                )
            }
            ClipboardKind::Text
                if ctx.bubbles_enabled
                    && ctx.clipboard_text_burst_4s < CV_BURST_THRESHOLD
                    && self.cv_cooldown_ms == 0 =>
            {
                Some(
                    TimelineDirective::from_stage("happy", "ambient", Some(1600))
                        .with_intent(lumi_island::BubbleIntent::ClipboardCopy, "已复制"),
                )
            }
            _ => None,
        }
    }
}
