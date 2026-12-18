//! 狂按退格与删稿安慰事件线（域: `input_backspace`，无气泡）。

pub const DEFAULT_JSON: &str = r##"{
  "schema_version": 1,
  "id": "backspace_rage",
  "name": "狂按退格与删稿安慰",
  "trigger_domain": "input_backspace",
  "form": "event_pulse",
  "priority": "ambient",
  "allowed_styles": [
    "playful",
    "balanced"
  ],
  "auto_random": false,
  "cooldown_ms": 75000,
  "cooldown_exempt": false,
  "suppress_domains": [],
  "default_facing": "none",
  "enabled_by_default": true
}"##;

use std::collections::VecDeque;

use super::timeline_registry::{
    Expression, FacingPolicy, Gesture, GestureOverride, IslandTimeline, ReactionPriority, RobotFx,
    TimelineContext, TimelineDirective,
};

const COOLDOWN_MS: u64 = 30_000;

#[derive(Debug, Clone, Copy)]
struct Stage {
    expression: Expression,
    gesture: GestureOverride,
    fx: Option<RobotFx>,
    duration_ms: u64,
}

#[derive(Default)]
pub(crate) struct BackspaceRageTimeline {
    cooldown_ms: u64,
    queue: VecDeque<Stage>,
    remaining_ms: u64,
}

impl BackspaceRageTimeline {
    pub(crate) fn new() -> Self {
        Self {
            cooldown_ms: 0,
            queue: VecDeque::new(),
            remaining_ms: 0,
        }
    }

    fn emit_next(&mut self) -> Option<TimelineDirective> {
        let stage = self.queue.pop_front()?;
        self.remaining_ms = stage.duration_ms;
        Some(TimelineDirective {
            expression: stage.expression,
            priority: ReactionPriority::Ambient,
            duration_secs: Some(stage.duration_ms as f32 / 1000.0),
            gesture: stage.gesture,
            fx: stage.fx,
            facing: FacingPolicy::None,
            bubble: self.queue.is_empty().then(|| {
                super::timeline_registry::TimelineBubble(
                    Some(lumi_island::BubbleIntent::BackspaceRage),
                    "慢慢改".into(),
                )
            }),
        })
    }
}

impl IslandTimeline for BackspaceRageTimeline {
    fn id(&self) -> &'static str {
        "backspace_rage"
    }

    fn trigger_domain(&self) -> &'static str {
        "input_backspace"
    }

    fn tick(&mut self, dt_ms: u64, ctx: &TimelineContext) -> Option<TimelineDirective> {
        self.cooldown_ms = self.cooldown_ms.saturating_sub(dt_ms);

        if self.remaining_ms > 0 {
            self.remaining_ms = self.remaining_ms.saturating_sub(dt_ms);
            if self.remaining_ms == 0 {
                return self.emit_next();
            }
            return None;
        }

        if self.cooldown_ms > 0 {
            return None;
        }

        if ctx.backspace_burst_2s >= 12 || ctx.backspace_hold_ms >= 1500 {
            self.cooldown_ms = COOLDOWN_MS;
            self.queue.clear();
            self.queue.push_back(Stage {
                expression: Expression::Surprised,
                gesture: GestureOverride::Suppress,
                fx: Some(RobotFx::Sweat),
                duration_ms: 900,
            });
            self.queue.push_back(Stage {
                expression: Expression::Confused,
                gesture: GestureOverride::Explicit(Gesture::ChinRest),
                fx: Some(RobotFx::Question),
                duration_ms: 1400,
            });
            self.queue.push_back(Stage {
                expression: Expression::Praise,
                gesture: GestureOverride::Explicit(Gesture::ThumbsUp),
                fx: Some(RobotFx::Sparkle),
                duration_ms: 1400,
            });
            return self.emit_next();
        }

        None
    }
}
