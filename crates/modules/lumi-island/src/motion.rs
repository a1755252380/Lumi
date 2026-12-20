use std::time::Duration;

use lumi_core::{config::Island, expressions::Expression};

/// 挤压深度等级：半挤压作为侧移避让与全挤压贴边细条之间的过渡态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SqueezeLevel {
    /// 半挤压：窗口逼近并占满横向空间，但距停靠边仍有一定空隙
    Half,
    /// 全挤压：窗口贴近停靠边或最大化，彻底压扁为贴边细条
    Full,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum SqueezeStyle {
    Peek,
    Struggle,
    Push,
    Pout,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Squeeze {
    pub level: SqueezeLevel,
    pub style: SqueezeStyle,
    pub thickness: f32,
    pub time: f32,
}

impl Squeeze {
    pub fn depth(self) -> f32 {
        let compression = (1.0 - self.time / 0.18).clamp(0.0, 1.0);
        match self.level {
            SqueezeLevel::Half => {
                let target = (self.thickness + 10.0).clamp(18.0, 24.0);
                target + 5.0 * compression.powi(2)
            }
            SqueezeLevel::Full => self.thickness + 8.0 * compression.powi(2),
        }
    }

    pub fn span(self) -> f32 {
        match self.level {
            SqueezeLevel::Half => 112.0,
            SqueezeLevel::Full => 96.0,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum EntranceStyle {
    Pull,
    Slide,
    Liquid,
    Spring,
    Scan,
    Portal,
}

#[derive(Clone, Copy)]
pub(crate) struct Entrance {
    pub style: EntranceStyle,
    pub time: f32,
}

impl Entrance {
    fn duration(self) -> f32 {
        match self.style {
            EntranceStyle::Pull => 1.24,
            EntranceStyle::Scan | EntranceStyle::Portal => 0.82,
            _ => 0.62,
        }
    }

    pub fn progress(self) -> f32 {
        (self.time / self.duration()).clamp(0.0, 1.0)
    }
}

#[derive(Default)]
pub(crate) struct Presentation {
    pub squeeze: Option<Squeeze>,
    pub entrance: Option<Entrance>,
}

impl Presentation {
    pub fn set_squeeze(&mut self, request: Option<(SqueezeLevel, bool)>, config: &Island) -> bool {
        let next = request.map(|(level, maximized)| {
            let style = match config.squeeze_style.as_str() {
                "peek" => SqueezeStyle::Peek,
                "struggle" => SqueezeStyle::Struggle,
                "push" => SqueezeStyle::Push,
                "pout" => SqueezeStyle::Pout,
                _ if maximized => SqueezeStyle::Peek,
                _ => SqueezeStyle::Struggle,
            };
            let thickness = config.squeeze_thickness.clamp(6, 14) as f32;
            let time = if !config.robot_face_motion {
                0.9
            } else {
                match self.squeeze {
                    Some(s) if s.style == style && s.level == level => s.time,
                    // 从全挤压反向舒展到半挤压时保留已完成压缩态，避免先过冲再回弹的跳变。
                    Some(s)
                        if s.style == style
                            && s.level == SqueezeLevel::Full
                            && level == SqueezeLevel::Half =>
                    {
                        s.time.max(0.18)
                    }
                    _ => 0.0,
                }
            };
            Squeeze {
                level,
                style,
                thickness,
                time,
            }
        });
        let changed = next != self.squeeze;
        self.squeeze = next;
        if next.is_some() {
            self.entrance = None;
        }
        changed
    }

    pub fn play_entrance(&mut self, config: &Island) {
        if self.entrance.is_some() {
            return;
        }
        let style = match config.entrance_animation.as_str() {
            // 每次出场只抽取一次，后续帧沿用同一动画及其时长。
            "random" => {
                const STYLES: [EntranceStyle; 6] = [
                    EntranceStyle::Pull,
                    EntranceStyle::Slide,
                    EntranceStyle::Liquid,
                    EntranceStyle::Spring,
                    EntranceStyle::Scan,
                    EntranceStyle::Portal,
                ];
                STYLES[fastrand::usize(..STYLES.len())]
            }
            "peek_slide" => EntranceStyle::Slide,
            "liquid_drop" => EntranceStyle::Liquid,
            "spring_pop" => EntranceStyle::Spring,
            "cyber_scan" => EntranceStyle::Scan,
            "portal_warp" => EntranceStyle::Portal,
            "off" => {
                self.entrance = None;
                return;
            }
            _ => EntranceStyle::Pull,
        };
        self.entrance = (config.robot_face_motion && self.squeeze.is_none())
            .then_some(Entrance { style, time: 0.0 });
    }

    pub fn is_animating(&self) -> bool {
        self.entrance.is_some() || self.squeeze.is_some_and(|s| s.time < 0.9)
    }

    pub fn advance(&mut self, delta: Duration) -> bool {
        let moving = self.is_animating();
        let seconds = delta.as_secs_f32();
        if let Some(squeeze) = &mut self.squeeze {
            squeeze.time = (squeeze.time + seconds).min(0.9);
        }
        if let Some(entrance) = &mut self.entrance {
            entrance.time += seconds;
            if entrance.progress() >= 1.0 {
                self.entrance = None;
            }
        }
        moving
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gesture {
    Wave,
    Peace,
    ThumbsUp,
    Heart,
    Clap,
    Cover,
    ChinRest,
    Raise,
    Beat,
    Typing,
    Beckon,
    Push,
    Wipe,
    Shrug,
    Stretch,
}

impl Gesture {
    pub fn for_face(face: Expression) -> Option<Self> {
        use Expression as E;
        Some(match face {
            E::Wink | E::Angel => Self::Wave,
            E::Money | E::Offwork | E::GameWin | E::GameMvp => Self::Peace,
            E::Happy | E::Praise | E::Chewing => Self::ThumbsUp,
            E::Love => Self::Heart,
            E::Done | E::Proud => Self::Clap,
            E::Shy | E::Muted => Self::Cover,
            E::Thinking | E::Confused => Self::ChinRest,
            E::Idea | E::Notify => Self::Raise,
            E::Vibing | E::Singing | E::Rock | E::DJ | E::Bass | E::Chill => Self::Beat,
            E::Working | E::Overtime | E::Overloaded => Self::Typing,
            E::DropReady => Self::Beckon,
            E::Pushing | E::Yielding => Self::Push,
            E::Relieved | E::Hot => Self::Wipe,
            E::Annoyed | E::Boss | E::GameLag => Self::Shrug,
            E::Stretch | E::Yawn | E::Sleepy => Self::Stretch,
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_entrance_keeps_its_style_until_finished() {
        let mut config = Island {
            entrance_animation: "random".into(),
            ..Island::default()
        };
        let mut motion = Presentation::default();
        motion.play_entrance(&config);
        let style = motion.entrance.unwrap().style;
        motion.advance(Duration::from_millis(100));
        assert!(motion.entrance.unwrap().style == style);
        motion.advance(Duration::from_secs(2));
        assert!(motion.entrance.is_none());
        config.robot_face_motion = false;
        motion.play_entrance(&config);
        assert!(motion.entrance.is_none());
    }

    #[test]
    fn squeeze_remains_after_animation_and_recovery_can_play_entrance() {
        let config = Island::default();
        let mut motion = Presentation::default();
        motion.play_entrance(&config);
        assert!(motion.entrance.is_some());
        assert!(motion.set_squeeze(Some((SqueezeLevel::Half, false)), &config));
        assert!(motion.entrance.is_none());
        motion.advance(Duration::from_secs(3));
        assert!(!motion.is_animating());
        let half = motion.squeeze.unwrap();
        assert_eq!(half.level, SqueezeLevel::Half);
        assert!(half.depth() > config.squeeze_thickness as f32);
        assert!(motion.set_squeeze(Some((SqueezeLevel::Full, true)), &config));
        assert!(motion.is_animating());
        motion.advance(Duration::from_secs(3));
        assert!(!motion.is_animating());
        assert!(matches!(motion.squeeze.unwrap().style, SqueezeStyle::Peek));
        assert_eq!(motion.squeeze.unwrap().level, SqueezeLevel::Full);
        motion.set_squeeze(None, &config);
        motion.play_entrance(&config);
        assert!(motion.entrance.is_some());
        motion.advance(Duration::from_secs(3));
        assert!(!motion.is_animating());
    }
}
