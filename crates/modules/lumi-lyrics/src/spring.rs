/// AMLL 错峰弹簧物理参数（对齐原型）：
/// `stiffness = 138.0, damping = 18.8, delay_ms = min(260, dist * 42)`
pub const STIFFNESS: f32 = 138.0;
pub const DAMPING: f32 = 18.8;

#[derive(Clone, Copy, Debug)]
pub struct StaggeredSpring {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    delay_secs: f32,
}

impl Default for StaggeredSpring {
    fn default() -> Self {
        Self::new(0.0)
    }
}

impl StaggeredSpring {
    pub fn new(initial: f32) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
            delay_secs: 0.0,
        }
    }

    pub fn set_target(&mut self, target: f32, dist: usize) {
        if (self.target - target).abs() > 0.01 {
            self.target = target;
            self.delay_secs = (dist as f32 * 0.042).min(0.260);
        }
    }

    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
        self.delay_secs = 0.0;
    }

    pub fn step(&mut self, dt_secs: f32) -> bool {
        let dt = if dt_secs.is_finite() {
            dt_secs.clamp(0.0, 0.05)
        } else {
            0.0
        };
        if self.delay_secs > 0.0 {
            self.delay_secs = (self.delay_secs - dt).max(0.0);
            return true;
        }
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }
        let disp = self.value - self.target;
        let accel = -STIFFNESS * disp - DAMPING * self.velocity;
        self.velocity += accel * dt;
        self.value += self.velocity * dt;
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            false
        } else {
            true
        }
    }

    pub fn is_settled(&self) -> bool {
        self.delay_secs <= 0.0 && (self.value - self.target).abs() < 0.25 && self.velocity.abs() < 1.0
    }
}
