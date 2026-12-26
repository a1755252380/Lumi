use std::time::Duration;

use lumi_core::{config::Island, expressions::Expression, spring::{JellySpring, SpringSolver}};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ReactionPriority {
    Ambient = 0,
    Event = 1,
    Interactive = 2,
    Alert = 3,
}

/// 手势三态覆写策略：区分“按表情自动派生”、“强制关闭手势”与“显式指定手势”。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GestureOverride {
    /// 省略 `gesture` 字段：按 `Gesture::for_face(expression)` 自动匹配。
    #[default]
    Auto,
    /// 显式 `"none"`：强制关闭手势。
    Suppress,
    /// 显式指定标准手势。
    Explicit(crate::motion::Gesture),
}

/// 表情旁轻量微特效枚举（对齐 `docs/features/TIMELINE_SPEC.md` 3.4 节）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RobotFx {
    Question,
    Sweat,
    Sparkle,
    Anger,
    Sigh,
    Zzz,
    Steam,
    DotGreen,
    DotOrange,
    DotGreenOrange,
    AlertBlue,
    ScanLine,
    CheckGreen,
    ErrorRed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RobotMood {
    Idle,
    MusicBeat,
    AiThinking,
    LowBatteryAlert,
    Happy,
    Sleeping,
    Face(Expression),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RobotPose {
    pub eye_height: f32,
    pub eye_offset_x: f32,
    pub eye_offset_y: f32,
    pub mouth_curve: f32,
    pub mouth_open: f32,
    pub hand_alpha: f32,
    pub hand_y_offset: f32,
    pub body_stretch_y: f32,
    pub squeeze_eyes: bool,
    pub happy_eyes: bool,
    pub round_eyes: bool,
    pub mouth_wave: f32,
    pub shake_x: f32,
}

impl Default for RobotPose {
    fn default() -> Self {
        Self {
            eye_height: 1.0,
            eye_offset_x: 0.0,
            eye_offset_y: 0.0,
            mouth_curve: 0.65,
            mouth_open: 0.0,
            hand_alpha: 0.0,
            hand_y_offset: 0.0,
            body_stretch_y: 1.0,
            squeeze_eyes: false,
            happy_eyes: false,
            round_eyes: false,
            mouth_wave: 0.0,
            shake_x: 0.0,
        }
    }
}

pub struct RobotAnimator {
    pub mood: RobotMood,
    pub pose: RobotPose,
    pub(crate) climb_progress: f32,
    expressions: bool,
    motion: bool,
    gestures: bool,
    gesture_time: f32,
    gesture_override: GestureOverride,
    fx: Option<RobotFx>,
    mirror_x: bool,
    /// 轻量提示气泡（文本 + 剩余秒数，受自动消失铁律钳制在 1.6s ~ 3.0s）。
    bubble: Option<(String, f32)>,
    drag_hover: bool,
    avoidance_face: Option<Expression>,
    climb_timer: Option<f32>,
    reaction: Option<(RobotMood, f32, f32, ReactionPriority)>,
    last_expression: Option<Expression>,
    prev_expression: Option<Expression>,
    transition_t: f32,
    transition_active: bool,
    blink_remaining: f32,
    blink_index: usize,
    pub(crate) elapsed: f32,
    pub(crate) star_time: f32,
    eye_x: SpringSolver,
    eye_y: SpringSolver,
    stretch: JellySpring,
    hand_alpha: SpringSolver,
}

impl Default for RobotAnimator {
    fn default() -> Self {
        Self {
            mood: RobotMood::Idle,
            expressions: true,
            motion: true,
            gestures: true,
            gesture_time: 1.2,
            gesture_override: GestureOverride::Auto,
            fx: None,
            mirror_x: false,
            bubble: None,
            drag_hover: false,
            avoidance_face: None,
            pose: RobotPose::default(),
            climb_progress: 1.0,
            climb_timer: Some(0.0),
            reaction: None,
            last_expression: None,
            prev_expression: None,
            transition_t: 1.0,
            transition_active: false,
            blink_remaining: 0.0,
            blink_index: 0,
            elapsed: 0.0,
            star_time: 0.0,
            eye_x: SpringSolver::new(0.0, 21.0, 0.005),
            eye_y: SpringSolver::new(0.0, 21.0, 0.005),
            stretch: JellySpring::new(1.0, 23.0, 0.62, 0.001),
            hand_alpha: SpringSolver::new(0.0, 25.0, 0.005),
        }
    }
}

impl RobotAnimator {
    // 与绘制端共享淡入起点，尚不可见的目标不能成为下一次切换的离场表情。
    pub(crate) const FACE_FADE_IN_START: f32 = 0.10;

    pub(crate) fn configure(&mut self, config: &Island) {
        self.expressions = config.robot_expressions;
        self.gestures = config.robot_gestures;
        self.motion = !self.expressions || config.robot_face_motion;
        if !self.expressions && matches!(self.reaction, Some((RobotMood::Face(_), _, _, _))) {
            self.reaction = None;
        }
    }

    pub(crate) fn motion_enabled(&self) -> bool {
        self.motion
    }

    pub fn set_drag_hover(&mut self, hovering: bool) -> bool {
        if self.drag_hover == hovering {
            return false;
        }
        self.drag_hover = hovering;
        if hovering && self.motion {
            self.stretch.impulse(1.8);
        }
        true
    }

    pub fn is_drag_hover(&self) -> bool {
        self.drag_hover
    }

    /// 仅在反应可参与展示时推进陪伴剧情，避免低优先级反应被吞后仍解锁。
    pub fn accepts_reaction(&self, priority: ReactionPriority) -> bool {
        self.expressions && self.reaction.is_none_or(|(_, _, _, active)| active <= priority)
    }

    pub fn react_with_priority(&mut self, expression: Expression, seconds: f32, priority: ReactionPriority) {
        self.react_with_details(
            expression,
            seconds,
            priority,
            GestureOverride::Auto,
            None,
            false,
            None,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn react_with_details(
        &mut self,
        expression: Expression,
        seconds: f32,
        priority: ReactionPriority,
        gesture_override: GestureOverride,
        fx: Option<RobotFx>,
        mirror_x: bool,
        bubble: Option<&str>,
    ) {
        if !self.expressions {
            return;
        }
        if let Some((_, _, _, current)) = self.reaction
            && current > priority
        {
            return;
        }
        self.reaction = Some((RobotMood::Face(expression), seconds, 0.0, priority));
        self.gesture_override = gesture_override;
        self.fx = fx;
        self.mirror_x = mirror_x;
        if let Some(text) = bubble {
            self.show_bubble(text, Some(seconds));
        }
    }

    pub fn set_mood_details(
        &mut self,
        gesture_override: GestureOverride,
        fx: Option<RobotFx>,
        mirror_x: bool,
    ) {
        if self.reaction.is_none() {
            self.gesture_override = gesture_override;
            self.fx = fx;
            self.mirror_x = mirror_x;
        }
    }

    /// 展示轻量提示气泡；严格遵循自动消失约束（1.6s ~ 3.0s，默认 2.4s），连续触发时重置计时器。
    pub fn show_bubble(&mut self, text: &str, duration_secs: Option<f32>) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        let secs = duration_secs.unwrap_or(2.4).clamp(1.6, 3.0);
        self.bubble = Some((trimmed.to_owned(), secs));
    }

    pub fn clear_bubble(&mut self) {
        self.bubble = None;
    }

    #[allow(dead_code)]
    pub(crate) fn bubble_text(&self) -> Option<&str> {
        self.bubble.as_ref().map(|(text, _)| text.as_str())
    }

    pub(crate) fn mirror_x(&self) -> bool {
        self.mirror_x
    }

    pub(crate) fn fx(&self) -> Option<RobotFx> {
        self.fx
    }

    pub fn react(&mut self, expression: Expression, seconds: f32) {
        self.react_with_priority(expression, seconds, ReactionPriority::Interactive);
    }

    pub fn event_react(&mut self, expression: Expression, seconds: f32) {
        self.react_with_priority(expression, seconds, ReactionPriority::Event);
    }

    pub fn companion_react(&mut self, expression: Expression) {
        if self.reaction.is_none() {
            self.react_with_priority(expression, 2.0, ReactionPriority::Ambient);
        }
    }

    pub fn current_reaction_expression(&self) -> Option<Expression> {
        match self.reaction {
            Some((RobotMood::Face(expr), _, _, _)) => Some(expr),
            Some((RobotMood::Happy, _, _, _)) => Some(Expression::Happy),
            Some((RobotMood::AiThinking, _, _, _)) => Some(Expression::Thinking),
            Some((RobotMood::LowBatteryAlert, _, _, _)) => Some(Expression::LowAlert),
            _ => None,
        }
    }

    /// 音乐暂停时立即收起低优先级律动表情，避免歌声已停但小机器人继续飙歌的割裂感。
    pub fn clear_ambient_music_reaction(&mut self) {
        if let Some((
            RobotMood::Face(
                Expression::Singing
                | Expression::Rock
                | Expression::DJ
                | Expression::Bass
                | Expression::Vibing,
            ),
            _,
            _,
            ReactionPriority::Ambient,
        )) = self.reaction
        {
            self.reaction = None;
            self.gesture_override = GestureOverride::Auto;
            self.fx = None;
            self.mirror_x = false;
        }
    }

    pub(crate) fn finish_climb(&mut self) {
        self.climb_timer = None;
        self.climb_progress = 1.0;
    }

    pub(crate) fn gesture(&self) -> Option<(crate::motion::Gesture, f32)> {
        if !self.gestures {
            return None;
        }
        let gesture = match self.gesture_override {
            GestureOverride::Suppress => return None,
            GestureOverride::Explicit(g) => g,
            GestureOverride::Auto => crate::motion::Gesture::for_face(self.expression()?)?,
        };
        let clock = if !self.motion {
            0.0
        } else if self.drag_hover || self.mood == RobotMood::MusicBeat {
            self.elapsed
        } else if self.gesture_time < 1.2 {
            self.gesture_time
        } else {
            0.0
        };
        Some((gesture, clock))
    }

    fn gesture_is_moving(&self) -> bool {
        self.motion
            && (self.gesture_time < 1.2 || self.drag_hover || self.mood == RobotMood::MusicBeat)
            && self.gesture().is_some()
    }

    pub fn set_avoidance_face(&mut self, expression: Option<Expression>) {
        self.avoidance_face = expression;
    }

    pub(crate) fn expression(&self) -> Option<Expression> {
        if !self.expressions || self.climb_timer.is_some() {
            return None;
        }
        if self.drag_hover {
            return Some(Expression::DropReady);
        }
        if let Some(face) = self.avoidance_face
            && self.reaction.is_none_or(|(_, _, _, priority)| priority == ReactionPriority::Ambient)
        {
            return Some(face);
        }
        match self.mood {
            RobotMood::Idle => None,
            RobotMood::MusicBeat => Some(Expression::Vibing),
            RobotMood::AiThinking => Some(Expression::Thinking),
            RobotMood::LowBatteryAlert => Some(Expression::LowAlert),
            RobotMood::Happy => Some(Expression::Happy),
            RobotMood::Sleeping => Some(Expression::Sleepy),
            RobotMood::Face(expression) => Some(expression),
        }
    }

    pub fn trigger_happy(&mut self, seconds: f32) {
        if let Some((_, _, _, current)) = self.reaction
            && current > ReactionPriority::Interactive
        {
            return;
        }
        self.reaction = Some((RobotMood::Happy, seconds, 0.0, ReactionPriority::Interactive));
        self.stretch.impulse(2.8);
    }

    pub fn celebrate(&mut self) {
        self.drag_hover = false;
        if self.expressions {
            self.react_with_priority(Expression::Chewing, 1.4, ReactionPriority::Interactive);
        } else {
            self.trigger_happy(0.7);
        }
        self.star_time = 0.7;
        self.stretch.impulse(2.8);
    }

    pub fn trigger_poke_fx(&mut self) {
        self.star_time = 0.7;
        self.stretch.impulse(3.2);
    }

    pub fn alert_low_battery(&mut self) {
        self.reaction = Some((RobotMood::LowBatteryAlert, 1.6, 0.0, ReactionPriority::Alert));
    }

    pub(crate) fn think(&mut self) {
        if self.reaction.is_none() {
            self.reaction = Some((RobotMood::AiThinking, 0.75, 0.0, ReactionPriority::Ambient));
        }
    }

    pub fn blink_delay_ms(&self) -> Option<u32> {
        const INTERVALS: [u32; 5] = [2600, 3900, 3100, 4700, 3500];
        (self.motion && self.mood == RobotMood::Idle && !self.is_animating())
            .then(|| INTERVALS[self.blink_index % INTERVALS.len()])
    }

    pub fn blink(&mut self) {
        if self.blink_delay_ms().is_some() {
            self.blink_index = self.blink_index.wrapping_add(1);
            self.blink_remaining = 0.14;
        }
    }

    pub(crate) fn expression_transition(&self) -> (Option<Expression>, Option<Expression>, f32) {
        let current = self.expression();
        if self.transition_active && self.motion {
            (self.prev_expression, current, self.transition_t.clamp(0.0, 1.0))
        } else {
            (None, current, 1.0)
        }
    }

    pub(crate) fn frame_index(&self) -> usize {
        if !self.motion {
            return 0;
        }
        ((self.elapsed * 2.4) as usize) & 1
    }

    /// 返回当前实际展示的表情编号与微动画帧号，供陪伴聊天窗口实时同步。
    pub fn sync_face(&self) -> lumi_core::settings_ipc::ChatFaceSync {
        let expression = self.expression();
        let frame = if expression.is_some_and(|e| e.face().has_alt_frame()) {
            self.frame_index()
        } else {
            0
        };
        lumi_core::settings_ipc::ChatFaceSync {
            expression: expression.map(|e| e as usize),
            frame,
        }
    }

    pub fn is_animating(&self) -> bool {
        self.climb_timer.is_some()
            || self.transition_active
            || self.gesture_is_moving()
            || self.reaction.is_some()
            || self.bubble.is_some()
            || self.star_time > 0.0
            || self.blink_remaining > 0.0
            || (self.motion && matches!(self.mood, RobotMood::MusicBeat))
            || self.eye_x.is_active()
            || self.eye_y.is_active()
            || self.stretch.is_active()
            || self.hand_alpha.is_active()
    }

    pub fn update(
        &mut self,
        dt: Duration,
        mood: RobotMood,
        gaze_norm_x: f32,
        gaze_norm_y: f32,
        audio_energy: f32,
    ) -> bool {
        let previous = (
            self.pose,
            self.climb_progress,
            self.mood,
            self.frame_index(),
            self.transition_active,
            self.transition_t,
        );
        let seconds = dt.as_secs_f32();
        self.elapsed = (self.elapsed + seconds) % 100.0;
        let previous_star_time = self.star_time;
        self.star_time = (self.star_time - seconds).max(0.0);
        self.blink_remaining = (self.blink_remaining - seconds).max(0.0);
        if let Some(time) = self.climb_timer.as_mut() {
            *time += seconds;
        }
        if self.climb_timer.is_some_and(|time| time >= 1.15) {
            self.climb_timer = None;
        }
        if let Some((_, remaining)) = &mut self.bubble {
            *remaining -= seconds;
            if *remaining <= 0.0 {
                self.bubble = None;
            }
        }
        let mut reaction_age = 0.0_f32;
        if self.climb_timer.is_none()
            && let Some((_, remaining, age, _)) = &mut self.reaction
        {
            *remaining -= seconds;
            *age += seconds;
            reaction_age = *age;
            if *remaining <= 0.0 {
                self.reaction = None;
                self.gesture_override = GestureOverride::Auto;
                self.fx = None;
                self.mirror_x = false;
            }
        }
        self.mood = self.reaction.map_or(mood, |(mood, _, _, _)| mood);
        let gesture_was_moving = self.gesture_is_moving();
        let active_expr = self.expression();
        self.gesture_time = (self.gesture_time + seconds).min(100.0);
        if active_expr != self.last_expression {
            self.gesture_time = 0.0;
            if self.motion && self.climb_timer.is_none() {
                if !self.transition_active || self.transition_t > Self::FACE_FADE_IN_START {
                    self.prev_expression = self.last_expression;
                    self.transition_t = 0.0;
                    self.transition_active = true;
                    self.stretch.impulse(4.2);
                }
            } else {
                self.prev_expression = None;
                self.transition_t = 1.0;
                self.transition_active = false;
            }
            self.last_expression = active_expr;
        }
        if self.transition_active {
            self.transition_t += seconds / 0.24;
            if self.transition_t >= 1.0 || !self.motion {
                self.transition_t = 1.0;
                self.transition_active = false;
                self.prev_expression = None;
            }
        }
        self.pose = RobotPose::default();
        if !self.motion {
            self.climb_timer = None;
        }
        self.climb_progress = 1.0;
        let suppress_gaze = self
            .reaction
            .is_some_and(|(_, _, _, priority)| priority >= ReactionPriority::Interactive);
        let mut x = if suppress_gaze {
            0.0
        } else {
            gaze_norm_x.clamp(-1.0, 1.0) * 4.5
        };
        let mut y = if suppress_gaze {
            0.0
        } else {
            gaze_norm_y.clamp(-1.0, 1.0) * 2.8
        };
        let mut stretch = 1.0;
        let mut hands = 0.0;

        if let Some(time) = self.climb_timer {
            // Peek out, grip the edge, overshoot, then release.
            hands = 1.0;
            match time {
                t if t < 0.25 => {
                    self.climb_progress = 0.34 + 0.10 * (t / 0.25);
                    x = if t < 0.12 { -3.0 } else { 3.0 };
                    y = 1.0;
                    self.pose.hand_y_offset = -1.0;
                }
                t if t < 0.65 => {
                    let pull = (t - 0.25) / 0.40;
                    self.climb_progress = 0.44 + pull * 0.59;
                    stretch = 1.0 + 0.13 * (std::f32::consts::PI * pull).sin();
                    self.pose.squeeze_eyes = true;
                    self.pose.hand_y_offset = (pull * 12.0).sin() * 1.8;
                    self.pose.mouth_curve = -0.25;
                }
                t if t < 0.95 => {
                    self.climb_progress = 1.0 + 0.03 * (0.95 - t) / 0.30;
                    hands = 0.75;
                    self.pose.eye_height = 1.12;
                }
                t => {
                    hands = 0.0;
                    if (1.02..1.09).contains(&t) {
                        self.pose.eye_height = 0.14;
                    }
                }
            }
        } else {
            match self.mood {
                RobotMood::Idle => {
                    if self.blink_remaining > 0.0 {
                        let phase = self.blink_remaining / 0.14;
                        self.pose.eye_height = 1.0 - 0.86 * (std::f32::consts::PI * phase).sin();
                    }
                }
                RobotMood::MusicBeat => {
                    let beat = if self.motion { audio_energy.clamp(0.0, 1.0) } else { 0.0 };
                    y -= beat * 2.0;
                    stretch = 1.0 - beat * 0.035;
                    self.pose.mouth_curve = 0.85;
                    self.pose.mouth_open = beat * 0.7;
                }
                RobotMood::AiThinking => {
                    x = (self.elapsed * 5.0).sin() * 3.2;
                    y = -1.2;
                    self.pose.mouth_curve = 0.1;
                }
                RobotMood::LowBatteryAlert => {
                    hands = 1.0;
                    self.pose.hand_y_offset = (self.elapsed * 18.0).sin() * 1.4;
                    self.pose.shake_x = (self.elapsed * 36.0).sin() * 1.6;
                    self.pose.round_eyes = true;
                    self.pose.mouth_wave = 1.3;
                    self.pose.mouth_curve = -0.4;
                }
                RobotMood::Happy => {
                    self.pose.happy_eyes = true;
                    self.pose.mouth_curve = 1.0;
                    self.pose.mouth_open = 0.2;
                }
                RobotMood::Face(expression) => {
                    let t = self.elapsed;
                    match expression {
                        Expression::Peek => {
                            x *= 0.65;
                            y += (t * 2.6).sin() * 0.35;
                        }
                        Expression::Watching => {
                            x *= 0.45;
                            y = 0.35;
                        }
                        Expression::Working => {
                            x = 0.0;
                            y = 0.0;
                        }
                        Expression::Daydream => {
                            x = -1.0 + (t * 1.6).sin() * 0.7;
                            y = -0.5 + (t * 1.3).cos() * 0.45;
                        }
                        Expression::Happy | Expression::Done | Expression::Offwork | Expression::Money => {
                            let hop = (t * 6.0).sin().abs();
                            y -= hop * 1.35;
                            stretch = 1.0 + (t * 6.0).sin() * 0.04;
                        }
                        Expression::Love | Expression::Shy | Expression::Wink => {
                            x = (t * 3.8).sin() * 1.1;
                            y = (t * 3.8).cos() * 0.45;
                        }
                        Expression::Yawn | Expression::Stretch => {
                            let wave = (t * 2.2).sin().abs();
                            y -= wave * 1.0;
                            stretch = 1.0 + wave * 0.07;
                        }
                        Expression::Smug | Expression::Sunny => {
                            y = (t * 2.8).sin() * 0.4;
                        }
                        Expression::Shocked if reaction_age < 0.35 => {
                            stretch = 1.0 + (1.0 - reaction_age / 0.35) * 0.12;
                        }
                        Expression::Singing => {
                            let beat = if self.motion { audio_energy.clamp(0.0, 1.0) } else { 0.0 };
                            x = (t * 3.4).sin() * 1.35;
                            y = -beat * 1.6 - (t * 6.8).sin().abs() * 0.55;
                            stretch = 1.0 + (t * 6.8).sin() * 0.03;
                        }
                        Expression::Vibing => {
                            let beat = if self.motion { audio_energy.clamp(0.0, 1.0) } else { 0.0 };
                            y -= beat * 2.2 + (t * 4.2).sin() * 0.35;
                            stretch = 1.0 - beat * 0.06;
                        }
                        Expression::Dizzy => self.pose.shake_x = (t * 13.0).sin() * 1.3,
                        Expression::Cold if reaction_age < 1.1 => {
                            self.pose.shake_x = (t * 32.0).sin() * 1.0;
                        }
                        Expression::Angry | Expression::Error if reaction_age < 0.55 => {
                            self.pose.shake_x = (t * 26.0).sin() * 1.1;
                        }
                        Expression::DropReady => {
                            x *= 0.3;
                            y = 0.6;
                            stretch = 1.05;
                        }
                        _ => {}
                    }
                }
                RobotMood::Sleeping => {
                    x = 0.0;
                    y = 0.7;
                    self.pose.eye_height = 0.15;
                    self.pose.mouth_curve = 0.2;
                }
            }
        }
        if !self.motion {
            x = 0.0;
            y = 0.0;
            stretch = 1.0;
            hands = 0.0;
            self.pose.shake_x = 0.0;
            self.eye_x.snap(x);
            self.eye_y.snap(y);
            self.stretch.snap(stretch);
            self.hand_alpha.snap(hands);
        }
        self.eye_x.target(x);
        self.eye_y.target(y);
        self.stretch.target(stretch);
        self.hand_alpha.target(hands);
        self.eye_x.advance(dt);
        self.eye_y.advance(dt);
        self.stretch.advance(dt);
        self.hand_alpha.advance(dt);
        self.pose.eye_offset_x = self.eye_x.position();
        self.pose.eye_offset_y = self.eye_y.position();
        self.pose.body_stretch_y = self.stretch.position();
        self.pose.hand_alpha = self.hand_alpha.position();
        previous
            != (
                self.pose,
                self.climb_progress,
                self.mood,
                self.frame_index(),
                self.transition_active,
                self.transition_t,
            )
            || previous_star_time != self.star_time
            || (seconds > 0.0 && (gesture_was_moving || self.gesture_is_moving()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupted_face_does_not_flash_an_unseen_expression() {
        let mut robot = RobotAnimator::default();
        let mut step = |face, ms| {
            robot.update(
                Duration::from_millis(ms),
                RobotMood::Face(face),
                0.0,
                0.0,
                0.0,
            );
            robot.expression_transition()
        };
        step(Expression::Happy, 1500);
        let before = step(Expression::Sad, 16);
        let after = step(Expression::Notify, 0);
        assert_eq!(before.0, Some(Expression::Happy));
        assert_eq!(after, (before.0, Some(Expression::Notify), before.2));
        assert_eq!(
            step(Expression::Notify, 240),
            (None, Some(Expression::Notify), 1.0)
        );
    }

    #[test]
    fn entrance_and_blink_return_to_idle_without_a_frame_ticker() {
        let mut robot = RobotAnimator::default();
        let update = |robot: &mut RobotAnimator, millis| {
            robot.update(
                Duration::from_millis(millis),
                RobotMood::Idle,
                0.0,
                0.0,
                0.0,
            );
        };

        update(&mut robot, 125);
        assert!(robot.climb_progress < 0.5 && robot.pose.hand_alpha > 0.0);
        update(&mut robot, 310);
        assert!(robot.pose.squeeze_eyes && robot.is_animating());
        update(&mut robot, 300);
        assert!(robot.climb_progress > 1.0 && !robot.pose.squeeze_eyes);
        update(&mut robot, 350);
        assert!(robot.pose.eye_height < 0.3 && robot.is_animating());
        update(&mut robot, 1000);
        assert!(!robot.is_animating());
        assert!(robot.blink_delay_ms().is_some());

        robot.blink();
        update(&mut robot, 70);
        assert!(robot.pose.eye_height < 0.3 && robot.is_animating());
        update(&mut robot, 70);
        assert_eq!(robot.pose.eye_height, 1.0);
        assert!(!robot.is_animating());
    }
}
