use std::f32::consts::PI;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Milestone {
    pub price: f64,
    pub icon: &'static str,
    pub name: &'static str,
}

pub(crate) const MILESTONES: [Milestone; 4] = [
    Milestone { price: 15.0, icon: "☕", name: "咖啡" },
    Milestone { price: 25.0, icon: "🧋", name: "奶茶" },
    Milestone { price: 50.0, icon: "🍗", name: "疯狂星期四" },
    Milestone { price: 100.0, icon: "🍲", name: "小火锅" },
];

pub(crate) fn milestone_status(earned: f64) -> (Option<usize>, &'static Milestone, f64) {
    let mut reached = None;
    for (idx, item) in MILESTONES.iter().enumerate() {
        if earned >= item.price {
            reached = Some(idx);
        }
    }
    let next_idx = reached.map_or(0, |idx| (idx + 1).min(MILESTONES.len() - 1));
    let next = &MILESTONES[next_idx];
    let remaining = (next.price - earned).max(0.0);
    (reached, next, remaining)
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum OdoSlot {
    Dot,
    Digit {
        current: f32,
        target: f32,
        velocity: f32,
    },
}

#[derive(Debug, Default, Clone)]
pub(crate) struct Odometer {
    pub slots: Vec<OdoSlot>,
    last_text: String,
    pub pop: f32,
}

impl Odometer {
    pub fn set_value(&mut self, amount: f64) {
        let formatted = format!("{:.2}", amount.max(0.0));
        if formatted == self.last_text {
            return;
        }
        if formatted.len() != self.last_text.len() || self.slots.is_empty() {
            self.slots = formatted
                .chars()
                .map(|ch| {
                    if ch == '.' {
                        OdoSlot::Dot
                    } else {
                        let d = ch.to_digit(10).unwrap_or(0) as f32;
                        OdoSlot::Digit {
                            current: d,
                            target: d,
                            velocity: 0.0,
                        }
                    }
                })
                .collect();
        } else {
            for (slot, ch) in self.slots.iter_mut().zip(formatted.chars()) {
                if let OdoSlot::Digit { target, .. } = slot {
                    *target = ch.to_digit(10).unwrap_or(0) as f32;
                }
            }
        }
        self.last_text = formatted;
    }

    pub fn trigger_pop(&mut self) {
        self.pop = 1.0;
    }

    pub fn pop_scale(&self) -> f32 {
        if self.pop <= 0.0 {
            1.0
        } else {
            1.0 + 0.075 * (PI * self.pop).sin()
        }
    }

    pub fn is_animating(&self) -> bool {
        self.pop > 0.0
            || self.slots.iter().any(|slot| match *slot {
                OdoSlot::Dot => false,
                OdoSlot::Digit {
                    current,
                    target,
                    velocity,
                } => (current - target).abs() > 0.004 || velocity.abs() > 0.01,
            })
    }

    pub fn advance(&mut self, dt: f32) -> bool {
        let mut changed = false;
        if self.pop > 0.0 {
            self.pop = (self.pop - dt / 0.28).max(0.0);
            changed = true;
        }
        let stiffness = 140.0;
        let damping = 16.0;
        for slot in &mut self.slots {
            if let OdoSlot::Digit {
                current,
                target,
                velocity,
            } = slot
            {
                if (*current - *target).abs() <= 0.004 && velocity.abs() <= 0.01 {
                    if *current != *target || *velocity != 0.0 {
                        *current = *target;
                        *velocity = 0.0;
                        changed = true;
                    }
                    continue;
                }
                let force = (*target - *current) * stiffness;
                *velocity += (force - *velocity * damping) * dt;
                *current += *velocity * dt;
                *current = current.clamp(-0.35, 9.35);
                changed = true;
            }
        }
        changed
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum ParticleKind {
    Coin3d {
        radius: f32,
        spin: f32,
        spin_speed: f32,
    },
    Dust {
        size: f32,
        rot: f32,
    },
    Tag {
        yuan: u64,
    },
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Particle {
    pub kind: ParticleKind,
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub life: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SalaryCelebration {
    None,
    Tenth,
    WholeYuan,
    Milestone(usize),
}

pub(crate) struct SalaryFx {
    pub odometer: Odometer,
    pub shimmer: Option<f32>,
    pub particles: Vec<Particle>,
    pub card_hover: [f32; 4],
    pub ring_hover: [f32; 3],
    pub coin_button_hover: f32,
    pub pulse_phase: f32,
    last_tenth: Option<u64>,
    last_whole_yuan: Option<u64>,
    last_milestone: Option<Option<usize>>,
    rng: u32,
}

impl Default for SalaryFx {
    fn default() -> Self {
        Self {
            odometer: Odometer::default(),
            shimmer: None,
            particles: Vec::new(),
            card_hover: [0.0; 4],
            ring_hover: [0.0; 3],
            coin_button_hover: 0.0,
            pulse_phase: 0.0,
            last_tenth: None,
            last_whole_yuan: None,
            last_milestone: None,
            rng: 0x5EED_CAFE,
        }
    }
}

impl SalaryFx {
    fn rand_f32(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x & 0x00FF_FFFF) as f32 / 16_777_216.0
    }

    pub fn reset_tracking(&mut self) {
        self.last_tenth = None;
        self.last_whole_yuan = None;
        self.last_milestone = None;
    }

    /// 插件卸载或停用时清空工资专属动效与里程碑状态，避免残留粒子或悬停高亮。
    pub fn clear_salary_effects(&mut self) {
        self.reset_tracking();
        self.odometer = Odometer::default();
        self.shimmer = None;
        self.coin_button_hover = 0.0;
        self.card_hover[3] = 0.0;
        self.particles.retain(|p| matches!(p.kind, ParticleKind::Dust { .. }));
    }

    pub fn trigger_shimmer(&mut self) {
        self.shimmer = Some(0.0);
    }

    pub fn spawn_coin_burst(
        &mut self,
        x: f32,
        y: f32,
        intensity: f32,
        earned_yuan: u64,
    ) {
        let compact = y < 44.0;
        let coin_count = (4.0 * intensity).round().clamp(1.0, 14.0) as usize;
        let dust_count = (6.0 * intensity).round().clamp(2.0, 20.0) as usize;

        for _ in 0..coin_count {
            let (vx, vy) = if compact {
                let dir = if self.rand_f32() < 0.5 { -1.0 } else { 1.0 };
                let vx = dir * (28.0 + self.rand_f32() * 68.0);
                let vy = -8.0 + self.rand_f32() * 24.0;
                (vx, vy)
            } else {
                let angle = -PI / 2.0 + (self.rand_f32() - 0.5) * 1.55;
                let speed = (70.0 + self.rand_f32() * 80.0) * if intensity > 1.5 { 1.28 } else { 1.0 };
                (angle.cos() * speed, angle.sin() * speed - 12.0)
            };
            let ox = (self.rand_f32() - 0.5) * 28.0;
            let oy = (self.rand_f32() - 0.5) * 6.0;
            let radius = 5.5 + self.rand_f32() * 2.2;
            let spin = self.rand_f32() * std::f32::consts::TAU;
            let spin_speed = 8.0 + self.rand_f32() * 8.0;
            self.particles.push(Particle {
                kind: ParticleKind::Coin3d {
                    radius,
                    spin,
                    spin_speed,
                },
                x: x + ox,
                y: y + oy,
                vx,
                vy,
                life: 1.0,
            });
        }

        for _ in 0..dust_count {
            let (vx, vy) = if compact {
                let dir = if self.rand_f32() < 0.5 { -1.0 } else { 1.0 };
                (dir * (20.0 + self.rand_f32() * 55.0), -6.0 + self.rand_f32() * 22.0)
            } else {
                let angle = -PI / 2.0 + (self.rand_f32() - 0.5) * 1.9;
                let speed = 32.0 + self.rand_f32() * 58.0;
                (angle.cos() * speed, angle.sin() * speed)
            };
            let ox = (self.rand_f32() - 0.5) * 36.0;
            let oy = (self.rand_f32() - 0.5) * 8.0;
            let size = 2.5 + self.rand_f32() * 2.5;
            let rot = self.rand_f32() * PI;
            self.particles.push(Particle {
                kind: ParticleKind::Dust { size, rot },
                x: x + ox,
                y: y + oy,
                vx,
                vy,
                life: 1.0,
            });
        }

        if earned_yuan > 0 {
            self.particles.push(Particle {
                kind: ParticleKind::Tag { yuan: earned_yuan },
                x,
                y,
                vx: if compact { 18.0 } else { 0.0 },
                vy: if compact { -14.0 } else { -48.0 },
                life: 1.0,
            });
        }

        self.trim_particles();
    }

    pub fn spawn_mini_sparkles(&mut self, x: f32, y: f32) {
        let compact = y < 44.0;
        for _ in 0..4 {
            let dir = if self.rand_f32() < 0.5 { -1.0 } else { 1.0 };
            let vx = dir * (16.0 + self.rand_f32() * 38.0);
            let vy = if compact {
                -4.0 + self.rand_f32() * 18.0
            } else {
                -24.0 - self.rand_f32() * 26.0
            };
            let ox = (self.rand_f32() - 0.5) * 24.0;
            let oy = (self.rand_f32() - 0.5) * 6.0;
            let size = 2.4 + self.rand_f32() * 2.0;
            let rot = self.rand_f32() * PI;
            self.particles.push(Particle {
                kind: ParticleKind::Dust { size, rot },
                x: x + ox,
                y: y + oy,
                vx,
                vy,
                life: 0.9,
            });
        }
        self.trim_particles();
    }

    fn trim_particles(&mut self) {
        let overflow = self.particles.len().saturating_sub(72);
        self.particles.drain(..overflow);
    }

    pub fn sync_earnings(
        &mut self,
        amount: f64,
        origin_x: f32,
        origin_y: f32,
        allow_celebrate: bool,
    ) -> SalaryCelebration {
        self.odometer.set_value(amount);
        let tenths = (amount.max(0.0) * 10.0).floor() as u64;
        let whole = amount.max(0.0).floor() as u64;
        let earned_yuan = self.last_whole_yuan.map_or(0, |previous| whole.saturating_sub(previous));
        let (reached, _, _) = milestone_status(amount);

        let mut celebration = SalaryCelebration::None;
        if allow_celebrate {
            if let Some(prev_ms) = self.last_milestone {
                let crossed = match (prev_ms, reached) {
                    (None, Some(idx)) => Some(idx),
                    (Some(old), Some(new)) if new > old => Some(new),
                    _ => None,
                };
                if let Some(idx) = crossed {
                    self.odometer.trigger_pop();
                    self.trigger_shimmer();
                    self.spawn_coin_burst(origin_x, origin_y, 2.6, earned_yuan);
                    celebration = SalaryCelebration::Milestone(idx);
                }
            }
            if celebration == SalaryCelebration::None && earned_yuan > 0 {
                self.odometer.trigger_pop();
                self.trigger_shimmer();
                self.spawn_coin_burst(origin_x, origin_y, 1.0, earned_yuan);
                celebration = SalaryCelebration::WholeYuan;
            } else if celebration == SalaryCelebration::None
                && let Some(prev_tenth) = self.last_tenth
                && tenths > prev_tenth
            {
                self.odometer.trigger_pop();
                self.trigger_shimmer();
                self.spawn_mini_sparkles(origin_x, origin_y);
                celebration = SalaryCelebration::Tenth;
            }
        }
        self.last_tenth = Some(tenths);
        self.last_whole_yuan = Some(whole);
        self.last_milestone = Some(reached);
        celebration
    }

    pub fn trigger_coin_rain(&mut self, origin_x: f32, origin_y: f32) {
        self.odometer.trigger_pop();
        self.trigger_shimmer();
        self.spawn_coin_burst(origin_x, origin_y, 2.8, 0);
    }

    pub fn is_animating(
        &self,
        hovered_card: Option<usize>,
        hovered_ring: Option<usize>,
        hovered_coin_button: bool,
    ) -> bool {
        self.odometer.is_animating()
            || self.shimmer.is_some()
            || !self.particles.is_empty()
            || self.card_hover.iter().enumerate().any(|(idx, &v)| {
                let target = if hovered_card == Some(idx) { 1.0 } else { 0.0 };
                (v - target).abs() > 0.004
            })
            || self.ring_hover.iter().enumerate().any(|(idx, &v)| {
                let target = if hovered_ring == Some(idx) { 1.0 } else { 0.0 };
                (v - target).abs() > 0.004
            })
            || {
                let target = if hovered_coin_button { 1.0 } else { 0.0 };
                (self.coin_button_hover - target).abs() > 0.004
            }
    }

    pub fn advance(
        &mut self,
        dt: f32,
        hovered_card: Option<usize>,
        hovered_ring: Option<usize>,
        hovered_coin_button: bool,
    ) -> bool {
        let dt = dt.min(0.05);
        if dt <= 0.0 {
            return false;
        }
        let mut changed = self.odometer.advance(dt);
        self.pulse_phase = (self.pulse_phase + dt) % 600.0;

        if let Some(progress) = &mut self.shimmer {
            *progress += dt / 0.75;
            if *progress >= 1.0 {
                self.shimmer = None;
            }
            changed = true;
        }

        if !self.particles.is_empty() {
            self.particles.retain_mut(|p| {
                p.x += p.vx * dt;
                p.y += p.vy * dt;
                match &mut p.kind {
                    ParticleKind::Coin3d {
                        spin, spin_speed, ..
                    } => {
                        p.vy += 170.0 * dt;
                        *spin += *spin_speed * dt;
                        p.life -= dt * 1.05;
                    }
                    ParticleKind::Dust { rot, .. } => {
                        p.vy += 65.0 * dt;
                        *rot += dt * 4.0;
                        p.life -= dt * 1.35;
                    }
                    ParticleKind::Tag { .. } => {
                        p.vy += 20.0 * dt;
                        p.life -= dt * 1.1;
                    }
                }
                p.life > 0.0
            });
            changed = true;
        }

        let step = dt / 0.16;
        for (idx, value) in self.card_hover.iter_mut().enumerate() {
            let target = if hovered_card == Some(idx) { 1.0 } else { 0.0 };
            if (*value - target).abs() > 0.002 {
                *value = if target > *value {
                    (*value + step).min(1.0)
                } else {
                    (*value - step).max(0.0)
                };
                changed = true;
            } else if *value != target {
                *value = target;
                changed = true;
            }
        }
        for (idx, value) in self.ring_hover.iter_mut().enumerate() {
            let target = if hovered_ring == Some(idx) { 1.0 } else { 0.0 };
            if (*value - target).abs() > 0.002 {
                *value = if target > *value {
                    (*value + step).min(1.0)
                } else {
                    (*value - step).max(0.0)
                };
                changed = true;
            } else if *value != target {
                *value = target;
                changed = true;
            }
        }
        let coin_button_target = if hovered_coin_button { 1.0 } else { 0.0 };
        if (self.coin_button_hover - coin_button_target).abs() > 0.002 {
            self.coin_button_hover = if coin_button_target > self.coin_button_hover {
                (self.coin_button_hover + step).min(1.0)
            } else {
                (self.coin_button_hover - step).max(0.0)
            };
            changed = true;
        } else if self.coin_button_hover != coin_button_target {
            self.coin_button_hover = coin_button_target;
            changed = true;
        }

        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odometer_rolls_smoothly_and_triggers_whole_yuan_celebration() {
        let mut fx = SalaryFx::default();
        assert_eq!(
            fx.sync_earnings(14.80, 100.0, 24.0, true),
            SalaryCelebration::None
        );
        assert_eq!(fx.particles.len(), 0);

        // Crossing ¥15.00 hits both whole yuan and the ¥15 coffee milestone.
        assert_eq!(
            fx.sync_earnings(15.05, 100.0, 24.0, true),
            SalaryCelebration::Milestone(0)
        );
        assert!(fx.shimmer.is_some());
        assert!(!fx.particles.is_empty());
        assert!(fx.is_animating(None, None, false));

        // Advancing settles all animations cleanly.
        for _ in 0..180 {
            fx.advance(0.016, None, None, false);
        }
        assert!(!fx.is_animating(None, None, false));
    }

    #[test]
    fn earnings_show_crossed_yuan_while_coin_rain_has_no_earnings_label() {
        let mut fx = SalaryFx::default();
        assert_eq!(fx.sync_earnings(1.90, 100.0, 50.0, true), SalaryCelebration::None);
        assert_eq!(fx.sync_earnings(4.10, 100.0, 50.0, true), SalaryCelebration::WholeYuan);
        assert!(fx.particles.iter().any(|p| matches!(p.kind, ParticleKind::Tag { yuan: 3 })));
        let count = fx.particles.len();
        assert_eq!(fx.sync_earnings(4.10, 100.0, 50.0, true), SalaryCelebration::None);
        assert_eq!(fx.particles.len(), count);

        fx.particles.clear();
        fx.trigger_coin_rain(100.0, 50.0);
        assert!(fx.particles.iter().any(|p| matches!(p.kind, ParticleKind::Coin3d { .. })));
        assert!(fx.particles.iter().all(|p| !matches!(p.kind, ParticleKind::Tag { .. })));
    }
}
