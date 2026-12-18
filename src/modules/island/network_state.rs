pub const DEFAULT_JSON: &str = r##"{
  "schema_version": 1,
  "id": "network_state",
  "name": "网络断连与恢复守护",
  "trigger_domain": "network",
  "form": "state_takeover",
  "priority": "alert",
  "allowed_styles": [
    "playful",
    "balanced",
    "quiet"
  ],
  "debounce_ms": 2000,
  "condition": {
    "signal": "network_online",
    "op": "==",
    "value": false
  },
  "enter": {
    "expression": "shocked",
    "gesture": "raise",
    "fx": "question",
    "duration_ms": 800,
    "bubbles": [
      "断网了!"
    ]
  },
  "hold": {
    "expression": "offline",
    "gesture": "none",
    "fx": "none",
    "duration_ms": null
  },
  "exit": {
    "expression": "happy",
    "gesture": "thumbs_up",
    "fx": "sparkle",
    "duration_ms": 1500,
    "bubbles": [
      "满血复活",
      "连上啦~"
    ]
  }
}"##;

// 网络断连与恢复守护事件线 (`state_takeover`)。
// 对应配置: `network_state.timeline.json`

use super::timeline_registry::{FacingPolicy, IslandTimeline, TimelineContext, TimelineDirective};

const DEBOUNCE_MS: u64 = 2_000;
const ENTER_MS: u64 = 800;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Phase {
    #[default]
    Online,
    Debouncing(u64),
    Entering(u64),
    OfflineHold,
}

#[derive(Default)]
pub(crate) struct NetworkStateController {
    phase: Phase,
    bubble_toggle: bool,
}

impl IslandTimeline for NetworkStateController {
    fn id(&self) -> &'static str {
        "network_state"
    }

    fn trigger_domain(&self) -> &'static str {
        "network"
    }

    fn tick(&mut self, dt_ms: u64, ctx: &TimelineContext) -> Option<TimelineDirective> {
        if !ctx.network_online {
            match self.phase {
                Phase::Online => {
                    self.phase = Phase::Debouncing(dt_ms);
                    None
                }
                Phase::Debouncing(acc) => {
                    let next = acc.saturating_add(dt_ms);
                    if next >= DEBOUNCE_MS {
                        self.phase = Phase::Entering(0);
                        Some(
                            TimelineDirective::from_stage("shocked", "alert", Some(ENTER_MS))
                                .with_facing(FacingPolicy::None)
                                .with_intent(lumi_island::BubbleIntent::NetworkOffline, "断网了!"),
                        )
                    } else {
                        self.phase = Phase::Debouncing(next);
                        None
                    }
                }
                Phase::Entering(elapsed) => {
                    let next = elapsed.saturating_add(dt_ms);
                    if next >= ENTER_MS {
                        self.phase = Phase::OfflineHold;
                        Some(TimelineDirective::from_stage("offline", "alert", None))
                    } else {
                        self.phase = Phase::Entering(next);
                        None
                    }
                }
                Phase::OfflineHold => {
                    Some(TimelineDirective::from_stage("offline", "alert", None))
                }
            }
        } else {
            let prev = self.phase;
            self.phase = Phase::Online;
            match prev {
                Phase::Entering(_) | Phase::OfflineHold => {
                    self.bubble_toggle = !self.bubble_toggle;
                    let text = if self.bubble_toggle { "满血复活" } else { "连上啦~" };
                    Some(
                        TimelineDirective::from_stage("happy", "alert", Some(1_500))
                            .with_intent(lumi_island::BubbleIntent::NetworkRestored, text),
                    )
                }
                Phase::Online | Phase::Debouncing(_) => None,
            }
        }
    }
}
