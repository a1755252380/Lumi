//! 锁屏与休眠解锁重逢事件线（域: `session_lock`，无气泡）。

pub const DEFAULT_JSON: &str = r##"{
  "schema_version": 1,
  "id": "lock_screen_reunion",
  "name": "锁屏与休眠解锁重逢",
  "trigger_domain": "session_lock",
  "form": "event_pulse",
  "priority": "event",
  "allowed_styles": [
    "playful",
    "balanced"
  ],
  "auto_random": false,
  "cooldown_ms": 0,
  "cooldown_exempt": true,
  "suppress_domains": [
    "quiet_sleep",
    "daydream_pool"
  ],
  "default_facing": "none",
  "enabled_by_default": true
}"##;

use std::collections::VecDeque;

use super::timeline_registry::{
    Expression, FacingPolicy, Gesture, GestureOverride, IslandTimeline, ReactionPriority, RobotFx,
    TimelineContext, TimelineDirective,
};

#[derive(Debug, Clone, Copy)]
struct Stage {
    expression: Expression,
    gesture: GestureOverride,
    fx: Option<RobotFx>,
    duration_ms: u64,
}

#[derive(Default)]
pub(crate) struct LockScreenReunionTimeline {
    queue: VecDeque<Stage>,
    remaining_ms: u64,
}

impl LockScreenReunionTimeline {
    pub(crate) fn new() -> Self {
        Self {
            queue: VecDeque::new(),
            remaining_ms: 0,
        }
    }

    fn emit_next(&mut self) -> Option<TimelineDirective> {
        let stage = self.queue.pop_front()?;
        self.remaining_ms = stage.duration_ms;
        Some(TimelineDirective {
            expression: stage.expression,
            priority: ReactionPriority::Event,
            duration_secs: Some(stage.duration_ms as f32 / 1000.0),
            gesture: stage.gesture,
            fx: stage.fx,
            facing: FacingPolicy::None,
            bubble: self.queue.is_empty().then(|| {
                super::timeline_registry::TimelineBubble(
                    Some(lumi_island::BubbleIntent::LockScreenReunion),
                    "欢迎回来".into(),
                )
            }),
        })
    }
}

impl IslandTimeline for LockScreenReunionTimeline {
    fn id(&self) -> &'static str {
        "lock_screen_reunion"
    }

    fn trigger_domain(&self) -> &'static str {
        "session_lock"
    }

    fn suppress_domains(&self) -> &'static [&'static str] {
        &["quiet_sleep", "daydream_pool"]
    }

    fn tick(&mut self, dt_ms: u64, ctx: &TimelineContext) -> Option<TimelineDirective> {
        let away_secs = ctx.last_lock_away_secs.unwrap_or(0);
        if ctx.session_resumed_from_sleep || away_secs >= 120 {
            self.queue.clear();
            self.remaining_ms = 0;

            if ctx.session_resumed_from_sleep || away_secs >= 7200 {
                self.queue.push_back(Stage {
                    expression: Expression::Yawn,
                    gesture: GestureOverride::Explicit(Gesture::Stretch),
                    fx: Some(RobotFx::Zzz),
                    duration_ms: 1300,
                });
                self.queue.push_back(Stage {
                    expression: Expression::Stretch,
                    gesture: GestureOverride::Explicit(Gesture::Stretch),
                    fx: None,
                    duration_ms: 1300,
                });
                self.queue.push_back(Stage {
                    expression: Expression::Love,
                    gesture: GestureOverride::Explicit(Gesture::Heart),
                    fx: Some(RobotFx::Sparkle),
                    duration_ms: 2400,
                });
            } else if away_secs >= 900 {
                self.queue.push_back(Stage {
                    expression: Expression::Stretch,
                    gesture: GestureOverride::Explicit(Gesture::Stretch),
                    fx: None,
                    duration_ms: 1300,
                });
                self.queue.push_back(Stage {
                    expression: Expression::Happy,
                    gesture: GestureOverride::Explicit(Gesture::ThumbsUp),
                    fx: Some(RobotFx::Sparkle),
                    duration_ms: 2200,
                });
            } else {
                self.queue.push_back(Stage {
                    expression: Expression::Peek,
                    gesture: GestureOverride::Suppress,
                    fx: None,
                    duration_ms: 500,
                });
                self.queue.push_back(Stage {
                    expression: Expression::Happy,
                    gesture: GestureOverride::Explicit(Gesture::ThumbsUp),
                    fx: Some(RobotFx::Sparkle),
                    duration_ms: 2000,
                });
            }

            return self.emit_next();
        }

        if self.remaining_ms > 0 {
            self.remaining_ms = self.remaining_ms.saturating_sub(dt_ms);
            if self.remaining_ms == 0 {
                return self.emit_next();
            }
        }
        None
    }
}
