//! 疯狂切屏眼花事件线（域: `window_switch`，仅 Playful，无气泡）。

use lumi_core::expressions::{Expression, RobotFx};
use lumi_island::robot::ReactionPriority;

use super::timeline_registry::{
    FacingPolicy, GestureOverride, IslandTimeline, TimelineContext, TimelineDirective,
};

const COOLDOWN_MS: u64 = 45_000;

pub(crate) struct RapidWindowSwitchTimeline {
    cooldown_ms: u64,
    pending_dizzy_ms: u64,
}

impl RapidWindowSwitchTimeline {
    pub(crate) fn new() -> Self {
        Self {
            cooldown_ms: 0,
            pending_dizzy_ms: 0,
        }
    }
}

impl IslandTimeline for RapidWindowSwitchTimeline {
    fn id(&self) -> &'static str {
        "rapid_window_switch"
    }

    fn trigger_domain(&self) -> &'static str {
        "window_switch"
    }

    fn tick(&mut self, dt_ms: u64, ctx: &TimelineContext) -> Option<TimelineDirective> {
        self.cooldown_ms = self.cooldown_ms.saturating_sub(dt_ms);

        if self.pending_dizzy_ms > 0 {
            self.pending_dizzy_ms = self.pending_dizzy_ms.saturating_sub(dt_ms);
            if self.pending_dizzy_ms == 0 {
                return Some(TimelineDirective {
                    expression: Expression::Dizzy,
                    priority: ReactionPriority::Ambient,
                    duration_secs: Some(2.2),
                    gesture: GestureOverride::Suppress,
                    fx: Some(RobotFx::Sweat),
                    facing: FacingPolicy::None,
                    bubble: None,
                });
            }
            return None;
        }

        if self.cooldown_ms > 0 {
            return None;
        }

        if ctx.foreground_switch_burst_3s >= 4 {
            self.cooldown_ms = COOLDOWN_MS;
            self.pending_dizzy_ms = 900;
            return Some(TimelineDirective {
                expression: Expression::Peek,
                priority: ReactionPriority::Ambient,
                duration_secs: Some(0.9),
                gesture: GestureOverride::Suppress,
                fx: Some(RobotFx::Question),
                facing: FacingPolicy::None,
                bubble: None,
            });
        }

        None
    }
}
