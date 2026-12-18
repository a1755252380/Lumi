//! 大写锁定捂耳提醒事件线（域: `input_caps_lock`，无气泡）。

pub const DEFAULT_JSON: &str = r##"{
  "schema_version": 1,
  "id": "caps_lock_shout",
  "name": "大写锁定捂耳提醒",
  "trigger_domain": "input_caps_lock",
  "form": "state_takeover",
  "priority": "ambient",
  "allowed_styles": [
    "playful",
    "balanced"
  ],
  "auto_random": false,
  "cooldown_ms": 120000,
  "cooldown_exempt": false,
  "suppress_domains": [],
  "default_facing": "none",
  "enabled_by_default": true
}"##;

use super::timeline_registry::{
    Expression, FacingPolicy, Gesture, GestureOverride, IslandTimeline, ReactionPriority, RobotFx,
    TimelineContext, TimelineDirective,
};

const COOLDOWN_MS: u64 = 120_000;
const HABITUATE_MS: u64 = 4_000;

#[derive(Default)]
pub(crate) struct CapsLockShoutTimeline {
    active: bool,
    active_elapsed_ms: u64,
    cooldown_ms: u64,
}

impl CapsLockShoutTimeline {
    pub(crate) fn new() -> Self {
        Self {
            active: false,
            active_elapsed_ms: 0,
            cooldown_ms: 0,
        }
    }
}

impl IslandTimeline for CapsLockShoutTimeline {
    fn id(&self) -> &'static str {
        "caps_lock_shout"
    }

    fn trigger_domain(&self) -> &'static str {
        "input_caps_lock"
    }

    fn tick(&mut self, dt_ms: u64, ctx: &TimelineContext) -> Option<TimelineDirective> {
        self.cooldown_ms = self.cooldown_ms.saturating_sub(dt_ms);

        // 用户主动关掉 CapsLock：立刻清零冷却；若正在捂耳则松一口气
        if !ctx.caps_lock_on {
            self.cooldown_ms = 0;
            if self.active {
                self.active = false;
                self.active_elapsed_ms = 0;
                return Some(TimelineDirective {
                    expression: Expression::Relieved,
                    priority: ReactionPriority::Ambient,
                    duration_secs: Some(1.2),
                    gesture: GestureOverride::Explicit(Gesture::Wipe),
                    fx: Some(RobotFx::Sigh),
                    facing: FacingPolicy::None,
                    bubble: None,
                });
            }
            return None;
        }

        // 正在捂耳态：超时自动退场（避免常驻打扰）
        if self.active {
            self.active_elapsed_ms = self.active_elapsed_ms.saturating_add(dt_ms);
            if self.active_elapsed_ms >= HABITUATE_MS {
                self.active = false;
                self.active_elapsed_ms = 0;
                return None;
            }
            return Some(TimelineDirective {
                expression: Expression::Muted,
                priority: ReactionPriority::Ambient,
                duration_secs: None,
                gesture: GestureOverride::Explicit(Gesture::Cover),
                fx: Some(RobotFx::Sweat),
                facing: FacingPolicy::None,
                bubble: None,
            });
        }

        // 触发判定：CapsLock 开启且 5s 内连敲 >= 10 字母
        if self.cooldown_ms == 0 && ctx.caps_alpha_burst_5s >= 10 {
            self.active = true;
            self.active_elapsed_ms = 0;
            self.cooldown_ms = COOLDOWN_MS;
            return Some(TimelineDirective {
                expression: Expression::Surprised,
                priority: ReactionPriority::Ambient,
                duration_secs: Some(0.6),
                gesture: GestureOverride::Explicit(Gesture::Cover),
                fx: Some(RobotFx::Question),
                facing: FacingPolicy::None,
                bubble: Some(super::timeline_registry::TimelineBubble(
                    Some(lumi_island::BubbleIntent::CapsLockShout),
                    "小声点".into(),
                )),
            });
        }

        None
    }
}
