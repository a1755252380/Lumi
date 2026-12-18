//! 灵动岛左右拖动物理互动事件线（域: `island_drag`，无气泡）。

pub const DEFAULT_JSON: &str = r##"{
  "schema_version": 1,
  "id": "island_drag_physics",
  "name": "灵动岛左右拖动物理互动",
  "trigger_domain": "island_drag",
  "form": "state_takeover",
  "priority": "interactive",
  "allowed_styles": [
    "playful",
    "balanced",
    "quiet"
  ],
  "auto_random": false,
  "cooldown_ms": 0,
  "cooldown_exempt": true,
  "suppress_domains": [
    "pointer_petting",
    "window_avoidance"
  ],
  "default_facing": "none",
  "enabled_by_default": true
}"##;

use super::timeline_registry::{
    Expression, FacingPolicy, Gesture, GestureOverride, IslandTimeline, ReactionPriority, RobotFx,
    TimelineContext, TimelineDirective,
};

const FAST_VEL_PX_S: f32 = 750.0;
const DIZZY_REVERSALS: u8 = 3;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum DragPhase {
    #[default]
    Idle,
    SlowDrag,
    FastFling,
    DizzyLocked,
}

#[derive(Default)]
pub(crate) struct IslandDragPhysicsTimeline {
    phase: DragPhase,
    peak_abs_vx: f32,
}

impl IslandDragPhysicsTimeline {
    pub(crate) fn new() -> Self {
        Self {
            phase: DragPhase::Idle,
            peak_abs_vx: 0.0,
        }
    }
}

impl IslandTimeline for IslandDragPhysicsTimeline {
    fn id(&self) -> &'static str {
        "island_drag_physics"
    }

    fn trigger_domain(&self) -> &'static str {
        "island_drag"
    }

    fn suppress_domains(&self) -> &'static [&'static str] {
        &["pointer_petting", "window_avoidance"]
    }

    fn tick(&mut self, _dt_ms: u64, ctx: &TimelineContext) -> Option<TimelineDirective> {
        if ctx.island_dragging {
            let abs_vx = ctx.island_drag_vx.abs();
            if abs_vx > self.peak_abs_vx {
                self.peak_abs_vx = abs_vx;
            }

            if ctx.island_drag_wall_hit {
                let facing = if ctx.island_drag_vx < 0.0 {
                    FacingPolicy::Left
                } else {
                    FacingPolicy::Right
                };
                return Some(TimelineDirective {
                    expression: Expression::Squeezed,
                    priority: ReactionPriority::Interactive,
                    duration_secs: Some(0.6),
                    gesture: GestureOverride::Suppress,
                    fx: Some(RobotFx::Sweat),
                    facing,
                    bubble: Some(super::timeline_registry::TimelineBubble(
                        Some(lumi_island::BubbleIntent::DragWallHit),
                        "撞到啦".into(),
                    )),
                });
            }

            if ctx.island_drag_reversals_1500ms >= DIZZY_REVERSALS {
                self.phase = DragPhase::DizzyLocked;
            } else if self.phase != DragPhase::DizzyLocked {
                if abs_vx >= FAST_VEL_PX_S {
                    self.phase = DragPhase::FastFling;
                } else {
                    self.phase = DragPhase::SlowDrag;
                }
            }

            return match self.phase {
                DragPhase::DizzyLocked => Some(TimelineDirective {
                    expression: Expression::Dizzy,
                    priority: ReactionPriority::Interactive,
                    duration_secs: None,
                    gesture: GestureOverride::Suppress,
                    fx: Some(RobotFx::Sweat),
                    facing: FacingPolicy::None,
                    bubble: None,
                }),
                DragPhase::FastFling => {
                    let facing = if ctx.island_drag_vx > 0.0 {
                        FacingPolicy::Left
                    } else {
                        FacingPolicy::Right
                    };
                    Some(TimelineDirective {
                        expression: Expression::Shocked,
                        priority: ReactionPriority::Interactive,
                        duration_secs: None,
                        gesture: GestureOverride::Suppress,
                        fx: Some(RobotFx::Sweat),
                        facing,
                        bubble: None,
                    })
                }
                DragPhase::SlowDrag | DragPhase::Idle => {
                    let facing = if ctx.island_drag_vx < -10.0 {
                        FacingPolicy::Left
                    } else if ctx.island_drag_vx > 10.0 {
                        FacingPolicy::Right
                    } else {
                        FacingPolicy::TowardCursor
                    };
                    Some(TimelineDirective {
                        expression: Expression::Peek,
                        priority: ReactionPriority::Interactive,
                        duration_secs: None,
                        gesture: GestureOverride::Suppress,
                        fx: None,
                        facing,
                        bubble: None,
                    })
                }
            };
        }

        if self.phase != DragPhase::Idle {
            let prev = self.phase;
            let peak = self.peak_abs_vx;
            self.phase = DragPhase::Idle;
            self.peak_abs_vx = 0.0;

            return match prev {
                DragPhase::DizzyLocked => Some(TimelineDirective {
                    expression: Expression::Dizzy,
                    priority: ReactionPriority::Interactive,
                    duration_secs: Some(2.0),
                    gesture: GestureOverride::Suppress,
                    fx: Some(RobotFx::Sweat),
                    facing: FacingPolicy::None,
                    bubble: Some(super::timeline_registry::TimelineBubble(
                        Some(lumi_island::BubbleIntent::DragDizzy),
                        "有点晕".into(),
                    )),
                }),
                DragPhase::FastFling => Some(TimelineDirective {
                    expression: Expression::Relieved,
                    priority: ReactionPriority::Interactive,
                    duration_secs: Some(1.6),
                    gesture: GestureOverride::Explicit(Gesture::Wipe),
                    fx: Some(RobotFx::Sigh),
                    facing: FacingPolicy::None,
                    bubble: None,
                }),
                DragPhase::SlowDrag if peak >= FAST_VEL_PX_S => Some(TimelineDirective {
                    expression: Expression::Relieved,
                    priority: ReactionPriority::Interactive,
                    duration_secs: Some(1.6),
                    gesture: GestureOverride::Explicit(Gesture::Wipe),
                    fx: Some(RobotFx::Sigh),
                    facing: FacingPolicy::None,
                    bubble: None,
                }),
                _ => Some(TimelineDirective {
                    expression: Expression::Happy,
                    priority: ReactionPriority::Interactive,
                    duration_secs: Some(1.2),
                    gesture: GestureOverride::Explicit(Gesture::ThumbsUp),
                    fx: Some(RobotFx::Sparkle),
                    facing: FacingPolicy::None,
                    bubble: None,
                }),
            };
        }

        None
    }
}
