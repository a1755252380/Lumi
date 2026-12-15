//! 晃动前台窗口（Aero Shake）跟着晕事件线（域: `window_motion`，无气泡）。

use lumi_core::expressions::{Expression, Gesture, RobotFx};
use lumi_island::robot::ReactionPriority;

use super::timeline_registry::{
    FacingPolicy, GestureOverride, IslandTimeline, TimelineContext, TimelineDirective,
};

const COOLDOWN_MS: u64 = 30_000;

pub(crate) struct WindowShakeDizzyTimeline {
    shaking: bool,
    cooldown_ms: u64,
    pending_recover_ms: u64,
}

impl WindowShakeDizzyTimeline {
    pub(crate) fn new() -> Self {
        Self {
            shaking: false,
            cooldown_ms: 0,
            pending_recover_ms: 0,
        }
    }
}

impl IslandTimeline for WindowShakeDizzyTimeline {
    fn id(&self) -> &'static str {
        "window_shake_dizzy"
    }

    fn trigger_domain(&self) -> &'static str {
        "window_motion"
    }

    fn suppress_domains(&self) -> &'static [&'static str] {
        &["focus_typing", "video_watch", "daydream_pool"]
    }

    fn tick(&mut self, dt_ms: u64, ctx: &TimelineContext) -> Option<TimelineDirective> {
        self.cooldown_ms = self.cooldown_ms.saturating_sub(dt_ms);

        if self.pending_recover_ms > 0 {
            self.pending_recover_ms = self.pending_recover_ms.saturating_sub(dt_ms);
            if self.pending_recover_ms == 0 {
                return Some(TimelineDirective {
                    expression: Expression::Relieved,
                    priority: ReactionPriority::Event,
                    duration_secs: Some(0.9),
                    gesture: GestureOverride::Explicit(Gesture::Wipe),
                    fx: Some(RobotFx::Sigh),
                    facing: FacingPolicy::None,
                    bubble: None,
                });
            }
        }

        if ctx.window_shake_active {
            if !self.shaking && self.cooldown_ms > 0 {
                return None;
            }
            self.shaking = true;
            self.pending_recover_ms = 0;
            return Some(TimelineDirective {
                expression: Expression::Shocked,
                priority: ReactionPriority::Event,
                duration_secs: None,
                gesture: GestureOverride::Suppress,
                fx: Some(RobotFx::Sweat),
                facing: FacingPolicy::None,
                bubble: None,
            });
        }

        // 停止晃动边沿：进入晕眩结算
        if self.shaking {
            self.shaking = false;
            self.cooldown_ms = COOLDOWN_MS;
            self.pending_recover_ms = 2400;
            return Some(TimelineDirective {
                expression: Expression::Dizzy,
                priority: ReactionPriority::Event,
                duration_secs: Some(2.4),
                gesture: GestureOverride::Suppress,
                fx: Some(RobotFx::Sweat),
                facing: FacingPolicy::None,
                bubble: None,
            });
        }

        None
    }
}
