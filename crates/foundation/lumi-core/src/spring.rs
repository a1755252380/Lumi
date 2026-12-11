/// Analytic, critically damped spring. Large time steps remain stable.
#[derive(Debug, Clone, Copy)]
pub struct SpringSolver {
    position: f32,
    velocity: f32,
    target: f32,
    angular_frequency: f32,
    epsilon: f32,
}

impl SpringSolver {
    pub fn new(position: f32, angular_frequency: f32, epsilon: f32) -> Self {
        assert!(
            position.is_finite()
                && angular_frequency.is_finite()
                && angular_frequency > 0.0
                && epsilon.is_finite()
                && epsilon > 0.0
        );
        Self {
            position,
            velocity: 0.0,
            target: position,
            angular_frequency,
            epsilon,
        }
    }

    pub fn set_angular_frequency(&mut self, angular_frequency: f32) {
        assert!(angular_frequency.is_finite() && angular_frequency > 0.0);
        self.angular_frequency = angular_frequency;
    }

    pub fn snap(&mut self, position: f32) {
        assert!(position.is_finite());
        self.position = position;
        self.target = position;
        self.velocity = 0.0;
    }

    pub fn target(&mut self, target: f32) {
        assert!(target.is_finite());
        self.target = target;
    }

    pub fn position(&self) -> f32 {
        self.position
    }

    pub fn is_active(&self) -> bool {
        self.position != self.target || self.velocity != 0.0
    }

    pub fn advance(&mut self, elapsed: std::time::Duration) {
        if !self.is_active() {
            return;
        }
        let t = elapsed.as_secs_f32();
        let decay = (-self.angular_frequency * t).exp();
        if decay == 0.0 {
            self.position = self.target;
            self.velocity = 0.0;
            return;
        }
        let displacement = self.position - self.target;
        let slope = self.velocity + self.angular_frequency * displacement;
        self.position = self.target + (displacement + slope * t) * decay;
        self.velocity = (self.velocity - self.angular_frequency * slope * t) * decay;
        if (self.position - self.target).abs() <= self.epsilon
            && self.velocity.abs() <= self.epsilon
        {
            self.position = self.target;
            self.velocity = 0.0;
        }
    }
}

pub type Spring2D = [SpringSolver; 2];

/// Analytic underdamped spring for elastic / jelly-like overshoot and wobble.
#[derive(Debug, Clone, Copy)]
pub struct JellySpring {
    position: f32,
    velocity: f32,
    target: f32,
    angular_frequency: f32,
    damping_ratio: f32,
    epsilon: f32,
}

impl JellySpring {
    pub fn new(position: f32, angular_frequency: f32, damping_ratio: f32, epsilon: f32) -> Self {
        assert!(
            position.is_finite()
                && angular_frequency.is_finite()
                && angular_frequency > 0.0
                && damping_ratio.is_finite()
                && (0.05..1.0).contains(&damping_ratio)
                && epsilon.is_finite()
                && epsilon > 0.0
        );
        Self {
            position,
            velocity: 0.0,
            target: position,
            angular_frequency,
            damping_ratio,
            epsilon,
        }
    }

    pub fn target(&mut self, target: f32) {
        assert!(target.is_finite());
        self.target = target;
    }

    pub fn snap(&mut self, value: f32) {
        assert!(value.is_finite());
        self.position = value;
        self.target = value;
        self.velocity = 0.0;
    }

    pub fn impulse(&mut self, delta_velocity: f32) {
        if delta_velocity.is_finite() {
            self.velocity += delta_velocity;
        }
    }

    pub fn position(&self) -> f32 {
        self.position
    }

    pub fn target_value(&self) -> f32 {
        self.target
    }

    pub fn velocity(&self) -> f32 {
        self.velocity
    }

    pub fn is_active(&self) -> bool {
        self.position != self.target || self.velocity != 0.0
    }

    pub fn advance(&mut self, elapsed: std::time::Duration) {
        if !self.is_active() {
            return;
        }
        let t = elapsed.as_secs_f32();
        if t <= 0.0 {
            return;
        }
        let alpha = self.damping_ratio * self.angular_frequency;
        let decay = (-alpha * t).exp();
        if decay <= 1e-6 {
            self.position = self.target;
            self.velocity = 0.0;
            return;
        }
        let omega_d = self.angular_frequency * (1.0 - self.damping_ratio * self.damping_ratio).sqrt();
        let a = self.position - self.target;
        let b = (self.velocity + alpha * a) / omega_d;
        let (s, c) = (omega_d * t).sin_cos();
        self.position = self.target + decay * (a * c + b * s);
        self.velocity = decay * ((b * omega_d - a * alpha) * c - (a * omega_d + b * alpha) * s);
        if (self.position - self.target).abs() <= self.epsilon
            && self.velocity.abs() <= self.epsilon * self.angular_frequency
        {
            self.position = self.target;
            self.velocity = 0.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn converges_and_sleeps_after_retargeting() {
        let mut spring = SpringSolver::new(0.0, 20.0, 0.001);
        spring.target(1.0);
        spring.advance(Duration::from_millis(20));
        assert!(spring.is_active() && (0.0..1.0).contains(&spring.position()));
        spring.target(-1.0);
        for _ in 0..120 {
            spring.advance(Duration::from_millis(16));
        }
        assert!(!spring.is_active());
        assert_eq!(spring.position(), -1.0);
    }

    #[test]
    fn jelly_spring_overshoots_and_settles_cleanly() {
        let mut jelly = JellySpring::new(0.0, 22.0, 0.36, 0.001);
        jelly.target(1.0);
        let mut max_pos = 0.0_f32;
        for _ in 0..60 {
            jelly.advance(Duration::from_millis(16));
            max_pos = max_pos.max(jelly.position());
        }
        assert!(max_pos > 1.1, "expected elastic overshoot, got {max_pos}");
        for _ in 0..180 {
            jelly.advance(Duration::from_millis(16));
        }
        assert!(!jelly.is_active());
        assert_eq!(jelly.position(), 1.0);
    }
}
