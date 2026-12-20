//! 陪伴动作只使用已有的鼠标消息、拖动速度和时间线。慢速情绪变化不占用动画帧。
use super::companionship::{Companion, Mood};
use lumi_core::{config::Island, expressions::Expression as Face, spring::JellySpring};
use lumi_island::{GestureOverride, ReactionPriority, RobotMood, robot::RobotAnimator};
use std::time::{Duration, Instant};

const ATTEND: f32 = 0.28;
const LINGER: f32 = 0.24;
const REST: Duration = Duration::from_secs(90);

pub(super) fn enabled(cfg: &Island) -> bool {
    Companion::enabled(cfg)
        && cfg.companion_preferences.lively
        && cfg.robot_expressions
        && cfg.robot_face_motion
        && cfg
            .bubble_ai
            .personas
            .current()
            .is_none_or(|p| p.expression >= 30)
}

#[derive(Default)]
pub(super) struct CompanionMotion {
    pub gaze: Gaze,
    watching: bool,
    interrupted: Option<(Face, Instant)>,
    smile: Option<Instant>,
    last_smile: Option<Instant>,
    tired: Option<Instant>,
}

impl CompanionMotion {
    pub fn tired(&self, now: Instant) -> bool {
        self.tired
            .is_some_and(|at| now.saturating_duration_since(at) < REST)
    }

    /// 只暂停可恢复的空闲动作。专注、媒体、告警和有时效的事件都由原时间线负责。
    pub fn notice(&mut self, robot: &mut RobotAnimator, rubbing: bool, now: Instant) {
        let started = rubbing && !self.watching;
        self.watching = rubbing;
        if !started || self.tired(now) || !robot.accepts_reaction(ReactionPriority::Ambient) {
            return;
        }
        if let Some(face @ (Face::Daydream | Face::Slacking | Face::Chill | Face::Peek)) =
            robot.current_reaction_expression()
        {
            self.interrupted = Some((face, now));
            Self::glance(robot, Face::Watching, 1.2);
        }
    }

    /// 仅在摸头或长按的表情获准展示后调用。连续互动合并成一次余韵。
    pub fn touched(&mut self, face: Face, mood: Mood, now: Instant) {
        self.watching = false;
        self.smile = None;
        if mood == Mood::Resting {
            self.tired = Some(now);
            self.interrupted = None;
        } else {
            self.tired = None;
            if matches!(mood, Mood::Warm | Mood::Excited)
                && self
                    .last_smile
                    .is_none_or(|at| now.saturating_duration_since(at) >= Duration::from_secs(45))
                && matches!(
                    face,
                    Face::Happy | Face::Love | Face::Rock | Face::Shy | Face::Wink | Face::Proud
                )
            {
                self.smile = Some(now);
            }
        }
    }

    pub fn interrupt(&mut self) {
        self.interrupted = None;
        self.smile = None;
        self.watching = false;
    }

    /// 借用已有的活动轮询，只在空闲时轻轻回到之前的活动。连续忙碌时不播余韵，错过的笑容不补播。
    #[cfg(test)]
    pub fn settle(&mut self, robot: &mut RobotAnimator, now: Instant) {
        self.settle_with_busy(robot, now, false);
    }

    pub fn settle_with_busy(&mut self, robot: &mut RobotAnimator, now: Instant, busy: bool) {
        if busy
            || self.watching
            || robot.current_reaction_expression().is_some()
            || robot.mood != RobotMood::Idle
            || robot.is_drag_hover()
        {
            return;
        }
        if let Some((face, at)) = self.interrupted.take()
            && now.saturating_duration_since(at) < Duration::from_secs(5)
        {
            Self::glance(robot, face, 1.15);
            return;
        }
        if let Some(at) = self.smile {
            let elapsed = now.saturating_duration_since(at);
            if elapsed >= Duration::from_secs(7) {
                self.smile = None;
                if elapsed < Duration::from_secs(10) {
                    Self::glance(robot, Face::Happy, 0.95);
                    self.last_smile = Some(now);
                }
            }
        }
    }

    fn glance(robot: &mut RobotAnimator, face: Face, seconds: f32) {
        // 余韵不带庆祝手势或特效，也不抢占下一个真实事件。
        robot.react_with_details(
            face,
            seconds,
            ReactionPriority::Ambient,
            GestureOverride::Suppress,
            None,
            false,
            None,
        );
    }
}

pub(super) struct Gaze {
    tracking: bool,
    nearby: Option<[f32; 2]>,
    elapsed: f32,
    last: [f32; 2],
    inertia: [JellySpring; 2],
}

impl Default for Gaze {
    fn default() -> Self {
        Self {
            tracking: false,
            nearby: None,
            elapsed: LINGER,
            last: [0.; 2],
            inertia: std::array::from_fn(|_| JellySpring::new(0., 17., 0.52, 0.004)),
        }
    }
}

impl Gaze {
    pub fn approach(&mut self, direction: Option<[f32; 2]>) -> bool {
        let changed = self.nearby != direction;
        self.nearby = direction;
        changed
    }

    pub fn moving(&self) -> bool {
        let duration = if self.tracking { ATTEND } else { LINGER };
        self.elapsed < duration || self.inertia.iter().any(JellySpring::is_active)
    }

    /// 位移按岛的切向轴计算。身体已有独立的果冻弹簧，眼睛受冲击后继续沿原方向运动。
    pub fn impact(&mut self, vertical: bool, speed: f32) {
        self.inertia[usize::from(vertical)].impulse(19. * (speed / 800.).tanh());
    }

    pub fn advance(
        &mut self,
        dt: Duration,
        pointer: Option<[f32; 2]>,
        bubble: Option<[f32; 2]>,
        velocity: Option<[f32; 2]>,
        tired: bool,
    ) -> [f32; 2] {
        let pointer = pointer.filter(|_| velocity.is_none());
        if self.tracking != pointer.is_some() {
            self.tracking = pointer.is_some();
            self.elapsed = 0.;
        }
        self.elapsed += dt.as_secs_f32() * if tired { 0.55 } else { 1. };
        let mut target = if let Some(point) = pointer {
            self.nearby = None;
            // 路过时先瞥一眼，持续停留再跟随。移动消息不会重启注视时间。
            let t = ((self.elapsed - 0.09) / (ATTEND - 0.09)).clamp(0., 1.);
            let weight = (0.28 + 0.72 * t * t * (3. - 2. * t)) * if tired { 0.65 } else { 1. };
            self.last = point.map(|v| v * weight);
            self.last
        } else if velocity.is_some() {
            self.nearby = None;
            self.last = [0.; 2];
            self.elapsed = LINGER;
            self.last
        } else if self.elapsed < LINGER {
            self.last
        } else {
            self.nearby.or(bubble).unwrap_or_default()
        };
        for (axis, spring) in self.inertia.iter_mut().enumerate() {
            spring.target(velocity.map_or(0., |v| -0.76 * (v[axis] / 750.).tanh()));
            spring.advance(dt);
            target[axis] = (target[axis] + spring.position()).clamp(-1., 1.);
        }
        target
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::island::{
        petting_and_hold::RobotTouch,
        timeline_registry::{TimelineContext, TimelineRegistry},
    };
    use lumi_island::{BubbleIntent, IslandState};

    fn config() -> Island {
        let mut cfg = Island {
            enabled: true,
            robot_companionship: true,
            robot_expressions: true,
            robot_face_motion: true,
            robot_bubbles: false,
            robot_companion_style: "balanced".into(),
            ..Default::default()
        };
        cfg.companion_preferences.enabled = true;
        cfg.companion_preferences.lively = true;
        cfg
    }

    fn advance(robot: &mut RobotAnimator, ms: u64) {
        for _ in 0..ms / 10 {
            robot.update(Duration::from_millis(10), RobotMood::Idle, 0., 0., 0.);
        }
    }

    #[test]
    fn no_bubbles_required_and_switches_are_respected() {
        let mut cfg = config();
        assert!(enabled(&cfg));
        cfg.robot_face_motion = false;
        assert!(!enabled(&cfg));
        cfg.robot_face_motion = true;
        cfg.companion_preferences.lively = false;
        assert!(!enabled(&cfg));
        cfg.companion_preferences.lively = true;
        cfg.robot_companion_style = "quiet".into();
        assert!(!enabled(&cfg));
    }

    #[test]
    fn glance_follows_lingers_then_yields_to_bubble_and_stops() {
        let mut gaze = Gaze::default();
        let cursor = [1., -0.5];
        let direction = [-0.2, 0.3];
        let point = Some(cursor);
        let bubble = Some(direction);
        let ms = Duration::from_millis;
        let first = gaze.advance(ms(0), point, bubble, None, false);
        assert!(first[0] > 0. && first[0] < 0.5 && gaze.moving());
        assert_eq!(gaze.advance(ms(50), point, bubble, None, false), first);
        assert_eq!(gaze.advance(ms(250), point, bubble, None, false), cursor);
        assert!(!gaze.moving());
        assert_eq!(gaze.advance(ms(100), None, bubble, None, false), cursor);
        assert!(gaze.moving());
        assert_eq!(gaze.advance(ms(150), None, bubble, None, false), direction);
        assert!(!gaze.moving());
        assert_eq!(gaze.advance(ms(0), None, None, None, false), [0., 0.]);
    }

    #[test]
    fn eye_lag_bounces_on_either_axis_and_settles_at_different_frame_rates() {
        for fps in [60, 120, 144] {
            for axis in 0..2 {
                let mut gaze = Gaze::default();
                let mut robot = RobotAnimator::default();
                advance(&mut robot, 2000);
                let dt = Duration::from_secs_f32(1. / fps as f32);
                let mut v = [0.; 2];
                v[axis] = 950.;
                let mut rebound = false;
                for frame in 0..fps * 3 {
                    if frame == fps {
                        gaze.impact(axis == 1, v[axis]);
                    }
                    let p = gaze.advance(dt, None, None, (frame < fps).then_some(v), false);
                    assert!(p[axis].abs() <= 1.);
                    assert_eq!(p[1 - axis], 0.);
                    robot.update(dt, RobotMood::Idle, p[0], p[1], 0.);
                    let eye = [robot.pose.eye_offset_x, robot.pose.eye_offset_y][axis];
                    if frame == fps - 1 {
                        assert!(eye < -1.);
                    }
                    rebound |= frame > fps && eye > 0.1;
                }
                assert!(rebound);
                assert!(!robot.is_animating() && !gaze.moving());
            }
        }
    }

    #[test]
    fn pet_in_silence_interrupts_a_daydream_resumes_it_and_smiles_once() {
        let cfg = config();
        let mut state = IslandState::new(&cfg);
        let robot = &mut state.robot;
        advance(robot, 2000);
        robot.react_with_priority(Face::Daydream, 3., ReactionPriority::Ambient);
        let mut touch = RobotTouch::default();
        let mut registry = TimelineRegistry::build_default();
        let mut companion = Companion::default();
        let mut motion = CompanionMotion::default();
        let t = Instant::now();
        for step in 0..=15 {
            let now = t + Duration::from_millis(step * 100);
            touch.track(Some((5 * (step as i32 - 8).abs(), 0)), now);
            if step == 0 {
                continue;
            }
            advance(robot, 100);
            if step % 5 != 0 {
                continue;
            }
            let ctx = TimelineContext {
                robot_petted: touch.take_gestures(now).1,
                weekday: 3,
                local_minute: 860,
                ..Default::default()
            };
            let (mood, reaction) = registry.tick(500, &ctx);
            assert!(mood.is_none());
            if step < 15 {
                assert!(reaction.is_none());
                motion.notice(robot, touch.petting_in_progress(now), now);
                assert_eq!(robot.current_reaction_expression(), Some(Face::Watching));
                continue;
            }
            let r = reaction.unwrap();
            let event = r.bubble.unwrap().0.unwrap();
            assert_eq!(event, BubbleIntent::Petting);
            let mood = companion.observe(&cfg, &event, now);
            let b = companion
                .story
                .plan(&cfg, &event, mood, ctx.local_minute, now);
            let face = b.face.unwrap();
            motion.touched(face, mood, now);
            robot.react_with_priority(face, r.duration_secs, r.priority);
            advance(robot, 400);
            assert_eq!(robot.sync_face().expression, Some(face as usize));
        }
        advance(robot, 2000);
        motion.settle(robot, t + Duration::from_secs(4));
        assert_eq!(robot.current_reaction_expression(), Some(Face::Daydream));
        advance(robot, 1500);
        let next = t + Duration::from_secs(9);
        motion.touched(Face::Love, Mood::Excited, next);
        motion.settle(robot, next + Duration::from_secs(6));
        assert!(robot.current_reaction_expression().is_none());
        motion.settle(robot, next + Duration::from_secs(7));
        assert_eq!(robot.current_reaction_expression(), Some(Face::Happy));
        advance(robot, 1800);
        motion.settle(robot, next + Duration::from_secs(9));
        assert!(!robot.is_animating());
        motion.touched(Face::Love, Mood::Warm, next + Duration::from_secs(10));
        motion.settle(robot, next + Duration::from_secs(17));
        assert!(robot.current_reaction_expression().is_none());
    }

    #[test]
    fn alerts_cancel_idle_replies_and_fatigue_slows_attention() {
        let mut robot = RobotAnimator::default();
        let mut motion = CompanionMotion::default();
        let t = Instant::now();
        advance(&mut robot, 2000);
        motion.touched(Face::Love, Mood::Warm, t);
        robot.alert_low_battery();
        motion.notice(&mut robot, true, t);
        motion.interrupt();
        motion.settle(&mut robot, t + Duration::from_secs(7));
        assert_eq!(robot.current_reaction_expression(), Some(Face::LowAlert));
        advance(&mut robot, 2000);
        motion.settle(&mut robot, t + Duration::from_secs(9));
        assert!(robot.current_reaction_expression().is_none());
        motion.touched(Face::Sleepy, Mood::Resting, t);
        let point = Some([1., 0.]);
        let dt = Duration::from_millis(300);
        let slow = motion.gaze.advance(dt, point, None, None, motion.tired(t));
        let normal = Gaze::default().advance(dt, point, None, None, false);
        assert!(slow[0] < normal[0] && motion.gaze.moving());
        assert!(!motion.tired(t + REST));
    }
}
