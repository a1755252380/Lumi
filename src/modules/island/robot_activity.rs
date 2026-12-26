use std::time::{Duration, Instant};

use lumi_core::{config::RobotCompanionStyle, expressions::Expression};
use lumi_island::{BubbleIntent, RobotMood};
use windows::Win32::{
    Foundation::{POINT, RECT},
    System::SystemInformation::{GetLocalTime, GetTickCount},
    UI::{
        Input::KeyboardAndMouse::{GetAsyncKeyState, GetLastInputInfo, LASTINPUTINFO, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON},
        WindowsAndMessaging::GetCursorPos,
    },
};

const QUIET: Duration = Duration::from_secs(30);
const YAWN: Duration = Duration::from_secs(60);
const SLEEP: Duration = Duration::from_secs(180);
const REST_RESET: Duration = Duration::from_secs(120);
const ACTIVE_20M: Duration = Duration::from_secs(20 * 60);
const ACTIVE_30M: Duration = Duration::from_secs(30 * 60);
const ACTIVE_60M: Duration = Duration::from_secs(60 * 60);
const ACTIVE_90M: Duration = Duration::from_secs(90 * 60);
const ACTIVE_REPEAT: Duration = Duration::from_secs(30 * 60);
const TYPING_THINK_INTERVAL: Duration = Duration::from_secs(90);
const TYPING_FINISH_MIN: Duration = Duration::from_secs(30);
const LATE_NIGHT_YAWN: Duration = Duration::from_secs(25 * 60);
const INPUT_GRACE: Duration = Duration::from_secs(8);

#[derive(Default)]
pub(crate) struct RobotActivity {
    input: Option<(u32, (i32, i32))>,
    video_since: Option<Instant>,
    video_slacking_done: bool,
    focus_since: Option<Instant>,
    focus_last: Option<Instant>,
    last_typing_think: Option<Instant>,
    typing_finish_toggle: bool,
    // Continuous mouse/keyboard activity timeline without rest
    active_since: Option<Instant>,
    active_stage: u8,
    last_active_nudge: Option<Instant>,
    last_late_yawn: Option<Instant>,
    last_reaction: Option<Instant>,
    last_daydream: Option<Instant>,
    daydream_step: usize,
    peeked_in_quiet: bool,
    yawned_in_quiet: bool,
    was_quiet: bool,
    // Mouse "tease" (rapid horizontal sweeps near island)
    tease_dir: i8,
    tease_flips: u8,
    tease_window_start: Option<Instant>,
}

#[derive(Default)]
pub(crate) struct ActivityFace {
    pub mood: Option<RobotMood>,
    pub reaction: Option<(Expression, f32)>,
    /// 同步输出的陪伴气泡意图与上下文详情，供 Scene 接入 L1/L2/L3 统一气泡管线。
    pub bubble: Option<(BubbleIntent, Option<String>)>,
}

impl RobotActivity {
    /// 复用活动轮询的最后一次采样。只向动画提供岛外近距离的方向，岛内由实时悬停接管。
    pub(super) fn nearby_gaze(&self, bounds: [i32; 4], dpi: u32) -> Option<[f32; 2]> {
        let (_, (x, y)) = self.input?;
        let [left, top, right, bottom] = bounds;
        if left >= right || top >= bottom || dpi == 0 {
            return None;
        }
        let dx = (x - x.clamp(left, right)) as f32;
        let dy = (y - y.clamp(top, bottom)) as f32;
        let distance = dx.hypot(dy);
        let reach = 64. * dpi as f32 / 96.;
        if distance == 0. || distance >= reach {
            return None;
        }
        let scale = 0.32 * (1. - distance / reach) / distance;
        Some([dx * scale, dy * scale])
    }

    /// 返回 `(连续活动秒数, 纯键盘专注打字秒数)`，供统一 [`TimelineContext`] 消费。
    pub(crate) fn streak_metrics(&self) -> (u32, u32) {
        let now = Instant::now();
        let active_secs = self
            .active_since
            .map_or(0, |t| now.saturating_duration_since(t).as_secs() as u32);
        let typing_secs = self
            .focus_since
            .map_or(0, |t| now.saturating_duration_since(t).as_secs() as u32);
        (active_secs, typing_secs)
    }

    pub(crate) fn poll(
        &mut self,
        video: bool,
        in_work_hours: bool,
        style: RobotCompanionStyle,
        island_bounds: Option<RECT>,
        ambient_face: Option<Expression>,
    ) -> ActivityFace {
        if style == RobotCompanionStyle::Quiet {
            *self = Self::default();
            return ActivityFace::default();
        }
        let mut input = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            ..Default::default()
        };
        let mut cursor = POINT::default();
        if !unsafe { GetLastInputInfo(&mut input) }.as_bool()
            || unsafe { GetCursorPos(&mut cursor) }.is_err()
        {
            *self = Self::default();
            return ActivityFace::default();
        }
        let point = (cursor.x, cursor.y);
        let pointer_button = [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
            .iter().any(|key| unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0);
        let quiet_for = Duration::from_millis(u64::from(
            unsafe { GetTickCount() }.wrapping_sub(input.dwTime),
        ));
        let local = unsafe { GetLocalTime() };
        let local_minute = u32::from(local.wHour) * 60 + u32::from(local.wMinute);
        self.sample(
            Instant::now(),
            input.dwTime,
            point,
            pointer_button,
            quiet_for,
            video,
            in_work_hours,
            style,
            island_bounds,
            ambient_face,
            local_minute,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn sample(
        &mut self,
        now: Instant,
        input: u32,
        point: (i32, i32),
        pointer_button: bool,
        quiet_for: Duration,
        video: bool,
        in_work_hours: bool,
        style: RobotCompanionStyle,
        island_bounds: Option<RECT>,
        ambient_face: Option<Expression>,
        local_minute: u32,
    ) -> ActivityFace {
        if style == RobotCompanionStyle::Quiet {
            *self = Self::default();
            return ActivityFace::default();
        }
        let previous = self.input.replace((input, point));
        let moved = previous.is_some_and(|(_, old)| old != point) || pointer_button;
        let any_input = moved || previous.is_some_and(|(old, _)| old != input);
        let input_without_motion = previous.is_some_and(|(old, _)| old != input) && !moved;

        // Mouse tease detection (Playful mode only): rapid left-right sweeps near the island
        let mut teased = false;
        if style == RobotCompanionStyle::Playful
            && let Some((_, old)) = previous
            && let Some(bounds) = island_bounds
        {
            let cx = (bounds.left + bounds.right) / 2;
            let cy = (bounds.top + bounds.bottom) / 2;
            let near = (point.0 - cx).abs() <= 240 && (point.1 - cy).abs() <= 160;
            let dx = point.0 - old.0;
            if near && dx.abs() >= 24 {
                let dir = if dx > 0 { 1 } else { -1 };
                if self.tease_window_start.is_none_or(|at| now.saturating_duration_since(at) > Duration::from_secs(4)) {
                    self.tease_window_start = Some(now);
                    self.tease_flips = 0;
                    self.tease_dir = dir;
                } else if dir != self.tease_dir {
                    self.tease_dir = dir;
                    self.tease_flips = self.tease_flips.saturating_add(1);
                    if self.tease_flips >= 3 {
                        self.tease_flips = 0;
                        self.tease_window_start = None;
                        teased = true;
                    }
                }
            } else if !near {
                self.tease_flips = 0;
                self.tease_window_start = None;
            }
        }

        let (focus_delay, watch_delay, cooldown, daydream_interval) = match style {
            RobotCompanionStyle::Playful => (
                Duration::from_secs(15),
                Duration::from_secs(15),
                Duration::from_secs(8),
                Duration::from_secs(18),
            ),
            RobotCompanionStyle::Balanced => (
                Duration::from_secs(30),
                Duration::from_secs(45),
                Duration::from_secs(24),
                Duration::from_secs(75),
            ),
            RobotCompanionStyle::Quiet => return ActivityFace::default(),
        };

        // Continuous activity timeline (mouse or keyboard active without resting >= 2 min)
        let mut active_nudge: Option<(Expression, f32)> = None;
        if quiet_for >= REST_RESET {
            self.active_since = None;
            self.active_stage = 0;
            self.last_active_nudge = None;
        } else if any_input || quiet_for < QUIET {
            let since = *self.active_since.get_or_insert(now);
            let active_for = now.saturating_duration_since(since);
            if active_for >= ACTIVE_90M && self.active_stage < 4 {
                self.active_stage = 4;
                self.last_active_nudge = Some(now);
                active_nudge = Some((Expression::Sad, 3.6));
            } else if active_for >= ACTIVE_60M && self.active_stage < 3 {
                self.active_stage = 3;
                self.last_active_nudge = Some(now);
                active_nudge = Some((Expression::LowAlert, 3.6));
            } else if active_for >= ACTIVE_30M && self.active_stage < 2 {
                self.active_stage = 2;
                self.last_active_nudge = Some(now);
                active_nudge = Some((Expression::Yawn, 3.4));
            } else if active_for >= ACTIVE_20M && self.active_stage < 1 {
                self.active_stage = 1;
                self.last_active_nudge = Some(now);
                active_nudge = Some((Expression::Stretch, 3.4));
            } else if self.active_stage >= 4
                && self.last_active_nudge.is_none_or(|at| now.saturating_duration_since(at) >= ACTIVE_REPEAT)
            {
                self.active_stage = self.active_stage.saturating_add(1);
                self.last_active_nudge = Some(now);
                let expr = if self.active_stage & 1 == 1 { Expression::Stretch } else { Expression::Sad };
                active_nudge = Some((expr, 3.6));
            }
        }

        // Sustained typing detection + completion celebration
        let mut finished_typing = false;
        if moved || self.focus_last.is_some_and(|at| now.saturating_duration_since(at) > INPUT_GRACE) {
            if let Some(since) = self.focus_since.take()
                && now.saturating_duration_since(since) >= TYPING_FINISH_MIN
            {
                finished_typing = true;
            }
            self.focus_last = None;
            self.last_typing_think = None;
        }
        if input_without_motion {
            self.focus_since.get_or_insert(now);
            self.focus_last = Some(now);
        }

        let focus_elapsed = self.focus_since.map(|at| now.saturating_duration_since(at));
        let focused = focus_elapsed.is_some_and(|d| d >= focus_delay);
        let quiet = quiet_for >= QUIET;
        let woke = std::mem::replace(&mut self.was_quiet, quiet) && !quiet;
        if !quiet {
            self.peeked_in_quiet = false;
            self.yawned_in_quiet = false;
        }

        let mut face = ActivityFace::default();
        if teased {
            face.reaction = Some((Expression::Dizzy, 2.2));
            face.bubble = Some((BubbleIntent::RobotTease, None));
        } else if let Some(nudge) = active_nudge {
            face.reaction = Some(nudge);
            face.bubble = Some((BubbleIntent::FocusStreak, None));
        }

        if video {
            let since = *self.video_since.get_or_insert(now);
            let watched = now.saturating_duration_since(since);
            if watched >= watch_delay {
                if in_work_hours && !self.video_slacking_done && face.reaction.is_none() {
                    self.video_slacking_done = true;
                    face.reaction = Some((Expression::Slacking, 3.0));
                    face.bubble = Some((BubbleIntent::VideoSlacking, None));
                }
                face.mood = Some(RobotMood::Face(Expression::Watching));
            }
            return self.apply_cooldown(now, cooldown, face);
        }
        self.video_since = None;
        self.video_slacking_done = false;

        if woke {
            face.reaction = Some((Expression::Happy, 2.2));
            face.bubble = Some((BubbleIntent::IdleWake, None));
            return self.apply_cooldown(now, cooldown, face);
        }

        let local_hour = local_minute / 60;
        if quiet_for >= SLEEP {
            face.mood = Some(RobotMood::Sleeping);
        } else if quiet_for >= YAWN && !self.yawned_in_quiet {
            self.yawned_in_quiet = true;
            face.reaction.get_or_insert((Expression::Yawn, 2.8));
        } else if quiet_for >= QUIET && !self.peeked_in_quiet {
            self.peeked_in_quiet = true;
            face.reaction.get_or_insert((Expression::Peek, 2.4));
        } else if focused {
            face.mood = Some(RobotMood::Face(Expression::Working));
            let is_late_night = local_hour < 5;
            if is_late_night
                && focus_elapsed.is_some_and(|d| d >= LATE_NIGHT_YAWN)
                && self.last_late_yawn.is_none_or(|at| now.saturating_duration_since(at) >= LATE_NIGHT_YAWN)
            {
                self.last_late_yawn = Some(now);
                face.reaction.get_or_insert((Expression::Yawn, 2.6));
            } else if style == RobotCompanionStyle::Playful
                && focus_elapsed.is_some_and(|d| d >= TYPING_THINK_INTERVAL)
                && self.last_typing_think.is_none_or(|at| now.saturating_duration_since(at) >= TYPING_THINK_INTERVAL)
            {
                self.last_typing_think = Some(now);
                face.reaction.get_or_insert((Expression::Thinking, 2.8));
            }
        } else if finished_typing && face.reaction.is_none() {
            self.typing_finish_toggle = !self.typing_finish_toggle;
            let expr = if self.typing_finish_toggle { Expression::Smug } else { Expression::Done };
            face.reaction = Some((expr, 2.2));
            face.bubble = Some((BubbleIntent::TypingFinish, None));
        } else if face.reaction.is_none() {
            let last = *self.last_daydream.get_or_insert(now);
            if now.saturating_duration_since(last) >= daydream_interval {
                self.last_daydream = Some(now);
                let step = self.daydream_step;
                self.daydream_step = self.daydream_step.wrapping_add(1);
                let is_afternoon_slump = (13 * 60 + 30..=14 * 60 + 30).contains(&local_minute);
                let is_late = !(5..23).contains(&local_hour);
                let expr = if step % 5 == 4
                    && let Some(face) = ambient_face
                {
                    face
                } else if in_work_hours && step % 5 == 3 {
                    Expression::Slacking
                } else if (is_afternoon_slump || is_late) && step % 3 == 2 {
                    Expression::Yawn
                } else {
                    const POOL: [Expression; 11] = [
                        Expression::Wink,
                        Expression::Daydream,
                        Expression::Peek,
                        Expression::Happy,
                        Expression::Love,
                        Expression::Shy,
                        Expression::Smug,
                        Expression::Cat,
                        Expression::Ghost,
                        Expression::Alien,
                        Expression::Angel,
                    ];
                    POOL[step % POOL.len()]
                };
                face.reaction = Some((expr, 3.0));
                face.bubble = Some((BubbleIntent::IdleDaydream, None));
            }
        }

        self.apply_cooldown(now, cooldown, face)
    }

    fn apply_cooldown(&mut self, now: Instant, cooldown: Duration, mut face: ActivityFace) -> ActivityFace {
        if let Some((expr, _)) = face.reaction {
            let bypass = matches!(
                expr,
                Expression::Dizzy
                    | Expression::Slacking
                    | Expression::Yawn
                    | Expression::Peek
                    | Expression::Happy
                    | Expression::Stretch
                    | Expression::LowAlert
                    | Expression::Sad
            );
            if !bypass && self.last_reaction.is_some_and(|at| now.saturating_duration_since(at) < cooldown) {
                face.reaction = None;
            } else {
                self.last_reaction = Some(now);
            }
        }
        face
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearby_gaze_scales_on_negative_monitor_and_yields_inside() {
        let mut activity = RobotActivity::default();
        let bounds = [-700, -300, -600, -260];
        for dpi in [96, 120, 144, 192] {
            let offset = dpi as i32 / 3;
            activity.input = Some((1, (-700 - offset, -280)));
            assert_eq!(activity.nearby_gaze(bounds, dpi), Some([-0.16, 0.]));
            activity.input = Some((2, (-640, -260 + offset)));
            assert_eq!(activity.nearby_gaze(bounds, dpi), Some([0., 0.16]));
            activity.input = Some((3, (-640, -280)));
            assert_eq!(activity.nearby_gaze(bounds, dpi), None);
            activity.input = Some((4, (100, 120)));
            assert_eq!(activity.nearby_gaze(bounds, dpi), None);
        }
    }

    #[test]
    fn quiet_desk_peeks_yawns_sleeps_wakes_and_video_takes_priority() {
        let start = Instant::now();
        let mut activity = RobotActivity::default();
        let peek = activity.sample(start, 1, (0, 0), false, QUIET, false, false, RobotCompanionStyle::Playful, None, None, 14 * 60);
        assert_eq!(peek.reaction.map(|(e, _)| e), Some(Expression::Peek));
        let yawn = activity.sample(start + YAWN, 1, (0, 0), false, YAWN, false, false, RobotCompanionStyle::Playful, None, None, 14 * 60);
        assert_eq!(yawn.reaction.map(|(e, _)| e), Some(Expression::Yawn));
        let sleep = activity.sample(start + SLEEP, 1, (0, 0), false, SLEEP, false, false, RobotCompanionStyle::Playful, None, None, 14 * 60);
        assert_eq!(sleep.mood, Some(RobotMood::Sleeping));
        let wake = activity.sample(start + SLEEP + Duration::from_secs(2), 2, (1, 0), false, Duration::ZERO, false, false, RobotCompanionStyle::Playful, None, None, 14 * 60);
        assert_eq!(wake.reaction.map(|(e, _)| e), Some(Expression::Happy));

        // Watching video during work hours triggers Slacking easter egg + Watching mood
        activity.sample(start + SLEEP + Duration::from_secs(2), 2, (1, 0), false, Duration::ZERO, true, true, RobotCompanionStyle::Playful, None, None, 14 * 60);
        let watch = activity.sample(start + SLEEP + Duration::from_secs(20), 2, (1, 0), false, SLEEP, true, true, RobotCompanionStyle::Playful, None, None, 14 * 60);
        assert_eq!(watch.mood, Some(RobotMood::Face(Expression::Watching)));
        assert_eq!(watch.reaction.map(|(e, _)| e), Some(Expression::Slacking));
    }

    #[test]
    fn sustained_input_settles_into_focus_and_motion_clears_it() {
        let start = Instant::now();
        let mut activity = RobotActivity::default();
        for second in (0..=14).step_by(2) {
            assert_eq!(
                activity.sample(start + Duration::from_secs(second), second as u32, (0, 0), false, Duration::ZERO, false, false, RobotCompanionStyle::Playful, None, None, 14 * 60).mood,
                None
            );
        }
        assert_eq!(
            activity.sample(start + Duration::from_secs(18), 18, (0, 0), false, Duration::ZERO, false, false, RobotCompanionStyle::Playful, None, None, 14 * 60).mood,
            Some(RobotMood::Face(Expression::Working))
        );
        assert_eq!(
            activity.sample(start + Duration::from_secs(20), 20, (1, 0), false, Duration::ZERO, false, false, RobotCompanionStyle::Playful, None, None, 14 * 60).mood,
            None
        );
    }

    #[test]
    fn continuous_activity_without_rest_triggers_fatigue_timeline_and_resets_after_rest() {
        let start = Instant::now();
        let mut activity = RobotActivity::default();
        activity.sample(start, 1, (10, 10), false, Duration::ZERO, false, false, RobotCompanionStyle::Playful, None, None, 10 * 60);
        let at_20m = activity.sample(start + ACTIVE_20M, 2, (20, 10), false, Duration::ZERO, false, false, RobotCompanionStyle::Playful, None, None, 10 * 60 + 20);
        assert_eq!(at_20m.reaction.map(|(e, _)| e), Some(Expression::Stretch));
        let at_30m = activity.sample(start + ACTIVE_30M, 3, (30, 10), false, Duration::ZERO, false, false, RobotCompanionStyle::Playful, None, None, 10 * 60 + 30);
        assert_eq!(at_30m.reaction.map(|(e, _)| e), Some(Expression::Yawn));
        let at_60m = activity.sample(start + ACTIVE_60M, 4, (40, 10), false, Duration::ZERO, false, false, RobotCompanionStyle::Playful, None, None, 11 * 60);
        assert_eq!(at_60m.reaction.map(|(e, _)| e), Some(Expression::LowAlert));
        let at_90m = activity.sample(start + ACTIVE_90M, 5, (50, 10), false, Duration::ZERO, false, false, RobotCompanionStyle::Playful, None, None, 11 * 60 + 30);
        assert_eq!(at_90m.reaction.map(|(e, _)| e), Some(Expression::Sad));
        // Resting for 2 minutes resets the timeline
        activity.sample(start + ACTIVE_90M + REST_RESET, 5, (50, 10), false, REST_RESET, false, false, RobotCompanionStyle::Playful, None, None, 11 * 60 + 32);
        assert_eq!(activity.active_stage, 0);
    }
}
