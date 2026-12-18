pub const DEFAULT_JSON: &str = r##"{
  "schema_version": 1,
  "id": "petting_and_hold",
  "name": "慢速摸头与长按拎起互动",
  "trigger_domain": "pointer_petting",
  "form": "combo_gesture",
  "priority": "interactive",
  "allowed_styles": [
    "playful",
    "balanced",
    "quiet"
  ],
  "cooldown_ms": 6000,
  "suppress_domains": [
    "poke_combo"
  ],
  "hold_gesture": {
    "signal": "pointer_held_on_robot_ms",
    "threshold_ms": 450,
    "hold_action": {
      "expression": "surprised",
      "gesture": "raise",
      "fx": "sweat",
      "facing": "toward_cursor",
      "duration_ms": null
    },
    "release_action": {
      "expression": "shy",
      "gesture": "cover",
      "fx": "sparkle",
      "duration_ms": 1400,
      "bubbles": [
        "轻点捏~",
        "放开我呀"
      ]
    }
  },
  "pet_gesture": {
    "zone": "island_top",
    "speed_px_s_range": [
      20,
      180
    ],
    "min_duration_ms": 1500,
    "action": {
      "expression": "love",
      "gesture": "heart",
      "fx": "sparkle",
      "facing": "toward_cursor",
      "duration_ms": 2200,
      "bubbles": [
        "舒服~",
        "再摸摸"
      ]
    }
  }
}"##;

// 慢速摸头与长按拎起互动事件线 (`combo_gesture`)。
// 对应配置: `petting_and_hold.timeline.json`

use super::timeline_registry::{FacingPolicy, IslandTimeline, TimelineContext, TimelineDirective};

const HOLD_THRESHOLD_MS: u32 = 450;
const PET_MIN_SPEED: f32 = 20.0;
const PET_MAX_SPEED: f32 = 180.0;
const PET_REQUIRED_MS: u64 = 1_500;
const PET_COOLDOWN_MS: u64 = 6_000;

#[derive(Default)]
pub(crate) struct PettingAndHoldController {
    holding: bool,
    pet_acc_ms: u64,
    pet_cooldown_ms: u64,
    bubble_toggle: bool,
}

impl IslandTimeline for PettingAndHoldController {
    fn id(&self) -> &'static str {
        "petting_and_hold"
    }

    fn trigger_domain(&self) -> &'static str {
        "pointer_petting"
    }

    fn suppress_domains(&self) -> &'static [&'static str] {
        if self.holding {
            &["poke_combo"]
        } else {
            &[]
        }
    }

    fn tick(&mut self, dt_ms: u64, ctx: &TimelineContext) -> Option<TimelineDirective> {
        self.pet_cooldown_ms = self.pet_cooldown_ms.saturating_sub(dt_ms);

        // 1. 长按拎起/捏住（仅命中 PokeRobot 时由宿主累计 pointer_held_on_robot_ms）
        if ctx.pointer_held_on_robot_ms >= HOLD_THRESHOLD_MS {
            self.holding = true;
            self.pet_acc_ms = 0;
            return Some(
                TimelineDirective::from_stage("surprised", "interactive", None)
                    .with_facing(FacingPolicy::TowardCursor),
            );
        } else if self.holding {
            self.holding = false;
            self.bubble_toggle = !self.bubble_toggle;
            let text = if self.bubble_toggle { "轻点捏~" } else { "放开我呀" };
            return Some(
                TimelineDirective::from_stage("shy", "interactive", Some(1_400))
                    .with_intent(lumi_island::BubbleIntent::Hold, text),
            );
        }

        // 2. 慢速摸头（岛上方低速连续摩擦 1.5s）
        let in_pet_zone = ctx
            .cursor_rel
            .is_some_and(|(x, y)| x.abs() <= 1.2 && (-1.2..=0.8).contains(&y));
        let slow_rub = (PET_MIN_SPEED..=PET_MAX_SPEED).contains(&ctx.cursor_speed_px_s);

        if in_pet_zone && slow_rub && self.pet_cooldown_ms == 0 {
            self.pet_acc_ms = self.pet_acc_ms.saturating_add(dt_ms);
            if self.pet_acc_ms >= PET_REQUIRED_MS {
                self.pet_acc_ms = 0;
                self.pet_cooldown_ms = PET_COOLDOWN_MS;
                self.bubble_toggle = !self.bubble_toggle;
                let text = if self.bubble_toggle { "舒服~" } else { "再摸摸" };
                return Some(
                    TimelineDirective::from_stage("love", "interactive", Some(2_200))
                        .with_facing(FacingPolicy::TowardCursor)
                        .with_intent(lumi_island::BubbleIntent::Petting, text),
                );
            }
        } else {
            self.pet_acc_ms = self.pet_acc_ms.saturating_sub(dt_ms);
        }

        None
    }
}
