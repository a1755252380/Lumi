//! 狂按退格与删稿安慰事件线（域: `input_backspace`，无气泡）。

use std::collections::VecDeque;

use lumi_core::expressions::{Expression, Gesture, RobotFx};
use lumi_island::robot::ReactionPriority;

use super::timeline_registry::{
    FacingPolicy, GestureOverride, IslandTimeline, TimelineContext, TimelineDirective,
};

const COOLDOWN_MS: u64 = 75_000;

#[derive(Debug, Clone, Copy)]
struct Stage {
    expression: Expression,
    gesture: GestureOverride,
    fx: Option<RobotFx>,
    duration_ms: u64,
}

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
            bubble: None,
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
