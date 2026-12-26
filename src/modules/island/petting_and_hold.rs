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
use std::time::{Duration, Instant};

const HOLD_THRESHOLD: Duration = Duration::from_millis(450);
const PET_MIN_SPEED: f32 = 15.0;
const PET_MAX_SPEED: f32 = 320.0;
const PET_REQUIRED_MS: u64 = 750;
const PET_COOLDOWN: Duration = Duration::from_secs(5);

/// 鼠标消息比时间线轮询密集。只保留本次手势的位移和时长，不记录轨迹。
#[derive(Default)]
pub(super) struct RobotTouch {
    pressed: Option<Instant>,
    released: bool,
    motion: Option<Motion>,
    pet_ready: bool,
    last_pet: Option<Instant>,
}

struct Motion {
    point: (i32, i32),
    moved: Instant,
    start: Instant,
    distance: f32,
    slow: Duration,
}

impl RobotTouch {
    pub fn press(&mut self, on_robot: bool, now: Instant) {
        self.pressed = on_robot.then_some(now);
        self.motion = None;
        self.pet_ready = false;
    }

    pub fn held_ms(&self, now: Instant) -> u32 {
        self.pressed.map_or(0, |at| {
            now.saturating_duration_since(at)
                .as_millis()
                .min(u32::MAX as u128) as u32
        })
    }

    pub fn release(&mut self, now: Instant) -> bool {
        let held = self
            .pressed
            .take()
            .is_some_and(|at| now.saturating_duration_since(at) >= HOLD_THRESHOLD);
        self.released |= held;
        held
    }

    pub fn cancel_press(&mut self) -> bool {
        // 正常松手也会紧跟 WM_CAPTURECHANGED，不能清掉已经确认的松手信号。
        self.pressed.take().is_some()
    }

    pub fn track(&mut self, point: Option<(i32, i32)>, now: Instant) {
        let Some(point) = point.filter(|_| {
            self.pressed.is_none()
                && !self.pet_ready
                && !self.released
                && self
                    .last_pet
                    .is_none_or(|at| now.saturating_duration_since(at) >= PET_COOLDOWN)
        }) else {
            self.motion = None;
            return;
        };
        // 以短段平均速度消除高频鼠标逐像素抖动。允许 350ms 内短暂停顿不断档。
        const SEGMENT: Duration = Duration::from_millis(100);
        if self
            .motion
            .as_ref()
            .is_none_or(|m| now.saturating_duration_since(m.moved) > Duration::from_millis(350))
        {
            self.motion = Some(Motion {
                point,
                moved: now,
                start: now,
                distance: 0.,
                slow: Duration::ZERO,
            });
            return;
        }
        let Some(m) = &mut self.motion else { return };
        if m.point == point {
            return;
        }
        m.distance +=
            (point.0.abs_diff(m.point.0) as f32).hypot(point.1.abs_diff(m.point.1) as f32);
        m.point = point;
        m.moved = now;
        let elapsed = now.saturating_duration_since(m.start);
        if elapsed >= SEGMENT {
            let speed = m.distance / elapsed.as_secs_f32();
            if (PET_MIN_SPEED..=PET_MAX_SPEED).contains(&speed) {
                m.slow += elapsed;
            } else {
                m.slow = Duration::ZERO;
            }
            m.start = now;
            m.distance = 0.;
            if m.slow >= Duration::from_millis(PET_REQUIRED_MS) {
                self.pet_ready = true;
                self.motion = None;
            }
        }
    }

    pub fn take_gestures(&mut self, now: Instant) -> (bool, bool) {
        let pet = std::mem::take(&mut self.pet_ready);
        if pet {
            self.last_pet = Some(now);
        }
        (std::mem::take(&mut self.released), pet)
    }

    /// 只用于摸头前的注意动作，尚未达到完整手势阈值，不产生气泡或互动记录。
    pub fn petting_in_progress(&self, now: Instant) -> bool {
        self.motion.as_ref().is_some_and(|m| {
            m.slow >= Duration::from_millis(350)
                && now.saturating_duration_since(m.moved) <= Duration::from_millis(200)
        })
    }
}

#[derive(Default)]
pub(crate) struct PettingAndHoldController {
    holding: bool,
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
        if self.holding { &["poke_combo"] } else { &[] }
    }

    fn tick(&mut self, _dt_ms: u64, ctx: &TimelineContext) -> Option<TimelineDirective> {
        // 450ms 长按可能完全落在两个 500ms 轮询之间，松手以按键消息为准。
        self.holding = Duration::from_millis(ctx.pointer_held_on_robot_ms.into()) >= HOLD_THRESHOLD;
        if ctx.robot_hold_released {
            self.bubble_toggle = !self.bubble_toggle;
            let text = if self.bubble_toggle {
                "轻点捏~"
            } else {
                "放开我呀"
            };
            return Some(
                TimelineDirective::from_stage("shy", "interactive", Some(1_400))
                    .with_intent(lumi_island::BubbleIntent::Hold, text),
            );
        }

        if self.holding {
            return Some(
                TimelineDirective::from_stage("surprised", "interactive", None)
                    .with_facing(FacingPolicy::TowardCursor),
            );
        }
        if ctx.robot_petted {
            self.bubble_toggle = !self.bubble_toggle;
            let text = if self.bubble_toggle {
                "舒服~"
            } else {
                "再摸摸"
            };
            return Some(
                TimelineDirective::from_stage("love", "interactive", Some(2_200))
                    .with_facing(FacingPolicy::TowardCursor)
                    .with_intent(lumi_island::BubbleIntent::Petting, text),
            );
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::super::timeline_registry::TimelineRegistry;
    use super::*;
    use lumi_island::BubbleIntent;

    #[test]
    fn release_between_ticks_and_observed_hold_each_fire_once() {
        let mut touch = RobotTouch::default();
        let mut registry = TimelineRegistry::default();
        registry.register(Box::<PettingAndHoldController>::default());
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut poll = |touch: &mut RobotTouch, ms| {
            let ctx = TimelineContext {
                pointer_held_on_robot_ms: touch.held_ms(at(ms)),
                robot_hold_released: touch.take_gestures(at(ms)).0,
                ..Default::default()
            };
            let (face, reaction) = registry.tick(500, &ctx);
            (
                face.is_some(),
                reaction.and_then(|r| r.bubble).and_then(|b| b.0),
            )
        };
        touch.press(true, start);
        assert!(!touch.release(at(449)));
        assert_eq!(poll(&mut touch, 500), (false, None));
        for ms in [500, 1000] {
            touch.press(true, at(ms));
            assert!(touch.release(at(ms + 450)));
            assert!(!touch.cancel_press());
            assert_eq!(
                poll(&mut touch, ms + 500),
                (false, Some(BubbleIntent::Hold))
            );
        }
        touch.press(true, at(1500));
        assert_eq!(poll(&mut touch, 2000), (true, None));
        assert!(touch.release(at(2100)));
        assert_eq!(poll(&mut touch, 2500), (false, Some(BubbleIntent::Hold)));
        assert_eq!(poll(&mut touch, 3000), (false, None));
        touch.press(true, at(3000));
        assert_eq!(poll(&mut touch, 3500), (true, None));
        assert!(touch.cancel_press());
        assert_eq!(poll(&mut touch, 4000), (false, None));
    }

    #[test]
    fn petting_requires_real_motion_and_respects_cooldown() {
        let mut touch = RobotTouch::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let rub = |touch: &mut RobotTouch, offset, steps, dx| {
            for i in 0..=steps {
                touch.track(Some(((i % 10) * dx, 0)), at(offset + i as u64 * 100));
            }
        };
        // 时长不足 750ms（600ms）不触发。
        rub(&mut touch, 0, 6, 4);
        assert!(!touch.take_gestures(at(1800)).1);
        // 途中移出重置进度，随后速度过快（400 px/s > PET_MAX_SPEED）也不触发。
        rub(&mut touch, 2000, 6, 4);
        touch.track(None, at(2650));
        rub(&mut touch, 2700, 12, 40);
        assert!(!touch.take_gestures(at(4800)).1);
        for offset in [5000, 11500] {
            for i in 0..=80 {
                let x = ((i as i32 % 40) - 20).abs();
                touch.track(Some((x, 0)), at(offset + i * 10));
                if i < 80 {
                    assert!(!touch.take_gestures(at(offset + i * 10)).1);
                }
            }
            assert!(touch.take_gestures(at(offset + 800)).1);
            // 5 秒冷却期内再次慢速抚摸不重复触发。
            rub(&mut touch, offset + 900, 10, 4);
            assert!(!touch.take_gestures(at(offset + 2500)).1);
        }
    }
}
