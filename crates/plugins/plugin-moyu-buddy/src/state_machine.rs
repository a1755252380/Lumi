//! Fast-Attack / Slow-Release 防抖状态机与 Lumi 灵动岛小表情联动推算。

use std::time::{Duration, Instant};

use lumi_sdk::slots::AmbientReaction;

use crate::config::MoyuConfig;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuardState {
    Watching,
    Triggered,
    Paused,
}

impl GuardState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Watching => "放哨中",
            Self::Triggered => "已触发切屏",
            Self::Paused => "已暂停",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GuardEvent {
    None,
    Trigger { reason: String },
    Restored { reason: String },
    Paused,
    Resumed,
}

/// 非紧急未知目标触发所需的最短持续时间，防止快速连检下 0.1s 抖动误切屏。
const UNKNOWN_MIN_DURATION: Duration = Duration::from_millis(450);

pub struct MoyuStateMachine {
    pub state: GuardState,
    pub hit_streak: u32,
    pub last_trigger_at: Option<Instant>,
    pub last_restore_at: Option<Instant>,
    first_hit_at: Option<Instant>,
    clear_since: Option<Instant>,
}

impl MoyuStateMachine {
    pub fn new() -> Self {
        Self {
            state: GuardState::Watching,
            hit_streak: 0,
            last_trigger_at: None,
            last_restore_at: None,
            first_hit_at: None,
            clear_since: None,
        }
    }

    /// 只能缩短已有确认窗口，禁止把暂停或关闭期间的证据带入。
    pub fn limit_streak(&mut self, hits: u32, since: Instant) {
        self.hit_streak = self.hit_streak.min(hits.saturating_sub(1));
        if let Some(at) = &mut self.first_hit_at {
            *at = (*at).max(since);
        }
    }
    // 中断期间没有新证据，不能跨中断累计确认或自动恢复时间。
    pub fn interrupted(&mut self) {
        self.clear_since = None;
        self.hit_streak = 0;
        self.first_hit_at = None;
    }
    #[cfg(test)]
    pub fn update(
        &mut self,
        threat_detected: bool,
        reason: &str,
        cfg: &MoyuConfig,
        now: Instant,
    ) -> GuardEvent {
        self.update_with_urgency(threat_detected, true, reason, cfg, now)
    }
    pub fn update_with_urgency(
        &mut self,
        threat_detected: bool,
        urgent: bool,
        reason: &str,
        cfg: &MoyuConfig,
        now: Instant,
    ) -> GuardEvent {
        if !cfg.enabled || self.state == GuardState::Paused {
            self.hit_streak = 0;
            self.first_hit_at = None;
            return GuardEvent::None;
        }

        match self.state {
            GuardState::Watching => {
                if threat_detected {
                    self.hit_streak = self.hit_streak.saturating_add(1);
                    let first_hit = *self.first_hit_at.get_or_insert(now);
                    let duration_ok =
                        urgent || now.duration_since(first_hit) >= UNKNOWN_MIN_DURATION;
                    let in_cooldown = self.last_trigger_at.is_some_and(|t| {
                        now.duration_since(t) < Duration::from_secs(cfg.cooldown_sec as u64)
                    });
                    if self.hit_streak >= cfg.confirm_frames.max(1) && duration_ok && !in_cooldown {
                        self.state = GuardState::Triggered;
                        self.last_trigger_at = Some(now);
                        self.hit_streak = 0;
                        self.first_hit_at = None;
                        self.clear_since = None;
                        return GuardEvent::Trigger {
                            reason: reason.to_owned(),
                        };
                    }
                } else {
                    self.hit_streak = 0;
                    self.first_hit_at = None;
                }
                GuardEvent::None
            }
            GuardState::Triggered => {
                if cfg.auto_restore {
                    if threat_detected {
                        self.clear_since = None;
                    } else {
                        match self.clear_since {
                            None => self.clear_since = Some(now),
                            Some(since) if now.duration_since(since) >= Duration::from_secs(10) => {
                                self.state = GuardState::Watching;
                                self.clear_since = None;
                                self.last_restore_at = Some(now);
                                return GuardEvent::Restored {
                                    reason: "无人超时自动恢复".into(),
                                };
                            }
                            _ => {}
                        }
                    }
                }
                GuardEvent::None
            }
            GuardState::Paused => GuardEvent::None,
        }
    }

    pub fn manual_trigger(&mut self, now: Instant, reason: &str) -> GuardEvent {
        self.state = GuardState::Triggered;
        self.last_trigger_at = Some(now);
        self.hit_streak = 0;
        self.first_hit_at = None;
        self.clear_since = None;
        GuardEvent::Trigger {
            reason: reason.to_owned(),
        }
    }

    pub fn restore(&mut self, now: Instant) -> GuardEvent {
        self.state = GuardState::Watching;
        self.hit_streak = 0;
        self.first_hit_at = None;
        self.clear_since = None;
        self.last_restore_at = Some(now);
        GuardEvent::Restored {
            reason: "手动恢复原样".into(),
        }
    }

    pub fn toggle_pause(&mut self) -> GuardEvent {
        self.hit_streak = 0;
        self.first_hit_at = None;
        if self.state == GuardState::Paused {
            self.state = GuardState::Watching;
            GuardEvent::Resumed
        } else {
            self.state = GuardState::Paused;
            GuardEvent::Paused
        }
    }

    /// 推算当前应联动的 Lumi 灵动岛小表情。
    pub fn resolve_reaction(
        &self,
        cfg: &MoyuConfig,
        raw_threat: bool,
        moyu_running: bool,
        camera_busy: bool,
        now: Instant,
    ) -> AmbientReaction {
        if !cfg.enabled || self.state == GuardState::Paused || camera_busy {
            return AmbientReaction::Sleepy;
        }
        if self.state == GuardState::Triggered {
            let elapsed = self
                .last_trigger_at
                .map(|t| now.duration_since(t))
                .unwrap_or(Duration::from_secs(10));
            if cfg.instant_work_face || elapsed >= Duration::from_millis(1200) {
                return AmbientReaction::Working;
            }
            return AmbientReaction::Boss;
        }
        if self
            .last_restore_at
            .is_some_and(|t| now.duration_since(t) < Duration::from_millis(2200))
        {
            return AmbientReaction::Relieved;
        }
        if self.hit_streak > 0 || raw_threat {
            return AmbientReaction::Wary;
        }
        if moyu_running {
            AmbientReaction::Slacking
        } else {
            AmbientReaction::Watching
        }
    }
}

pub fn reaction_cn_label(reaction: AmbientReaction) -> (&'static str, &'static str) {
    match reaction {
        AmbientReaction::Watching => ("Watching", "盯梢望风中"),
        AmbientReaction::Slacking => ("Slacking", "陪你摸鱼放哨中"),
        AmbientReaction::Wary => ("Wary", "斜眼警惕！有情况"),
        AmbientReaction::Boss => ("Boss", "老板来了！立刻切屏"),
        AmbientReaction::Working => ("Working", "认真搬砖中（装乖）"),
        AmbientReaction::Relieved => ("Relieved", "呼～安全了，已恢复"),
        AmbientReaction::Sleepy => ("Sleepy", "打盹休息 / 避让中"),
        _ => ("Watching", "放哨中"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_attack_and_manual_restore() {
        let mut sm = MoyuStateMachine::new();
        let cfg = MoyuConfig {
            confirm_frames: 2,
            cooldown_sec: 4,
            ..Default::default()
        };
        let t0 = Instant::now();
        assert_eq!(sm.update(true, "multi", &cfg, t0), GuardEvent::None);
        assert_eq!(
            sm.resolve_reaction(&cfg, true, true, false, t0),
            AmbientReaction::Wary
        );
        let t1 = t0 + Duration::from_millis(100);
        assert!(matches!(
            sm.update(true, "multi", &cfg, t1),
            GuardEvent::Trigger { .. }
        ));
        assert_eq!(
            sm.resolve_reaction(&cfg, true, true, false, t1),
            AmbientReaction::Boss
        );
        assert_eq!(
            sm.resolve_reaction(&cfg, true, true, false, t1 + Duration::from_millis(1500)),
            AmbientReaction::Working
        );
        let t2 = t1 + Duration::from_secs(2);
        assert!(matches!(sm.restore(t2), GuardEvent::Restored { .. }));
        assert_eq!(
            sm.resolve_reaction(&cfg, false, false, false, t2 + Duration::from_millis(300)),
            AmbientReaction::Relieved
        );
    }

    #[test]
    fn unknown_threat_respects_min_duration() {
        let mut sm = MoyuStateMachine::new();
        let cfg = MoyuConfig {
            confirm_frames: 2,
            cooldown_sec: 4,
            ..Default::default()
        };
        let t0 = Instant::now();
        assert_eq!(
            sm.update_with_urgency(true, false, "unknown", &cfg, t0),
            GuardEvent::None
        );
        // 100ms 内连续 2 帧但未满 450ms 最短持续时间，不应误触切屏。
        let t1 = t0 + Duration::from_millis(100);
        assert_eq!(
            sm.update_with_urgency(true, false, "unknown", &cfg, t1),
            GuardEvent::None
        );
        // 持续超过 450ms 后应正常触发。
        let t2 = t0 + Duration::from_millis(500);
        assert!(matches!(
            sm.update_with_urgency(true, false, "unknown", &cfg, t2),
            GuardEvent::Trigger { .. }
        ));
    }

    #[test]
    fn switched_target_cannot_borrow_previous_time() {
        let mut sm = MoyuStateMachine::new();
        let cfg = MoyuConfig::default();
        let t = Instant::now();
        sm.update_with_urgency(true, false, "A", &cfg, t);
        let b = t + Duration::from_millis(500);
        sm.limit_streak(1, b);
        assert_eq!(
            sm.update_with_urgency(true, false, "B", &cfg, b),
            GuardEvent::None
        );
        sm.limit_streak(2, b);
        assert!(matches!(
            sm.update_with_urgency(true, false, "B", &cfg, b + Duration::from_millis(460)),
            GuardEvent::Trigger { .. }
        ));
    }
}
