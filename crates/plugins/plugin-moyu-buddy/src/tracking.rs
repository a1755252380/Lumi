//! 轨迹仅提供短时关联证据。不能据此恢复窗口或写入人物档案。
use crate::{
    detector::{Detection, iou},
    profiles::OwnerMatch,
    sface,
};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    Low,
    Medium,
    High,
}
impl Quality {
    pub fn assess(d: &Detection, image: &[u8], strict: bool) -> Self {
        let light = image
            .as_chunks::<3>()
            .0
            .iter()
            .step_by(16)
            .map(|p| p[1] as usize)
            .sum::<usize>()
            / 784;
        let eyes = (d.points[0][0] - d.points[1][0]).hypot(d.points[0][1] - d.points[1][1]);
        let sharp = sface::clarity(image);
        if sharp < 1.5 || eyes < 14. || !(24..=235).contains(&light) {
            Self::Low
        } else if strict && sharp >= 2.2 && eyes >= 21. && (40..=220).contains(&light) {
            Self::High
        } else {
            Self::Medium
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "低",
            Self::Medium => "中",
            Self::High => "高",
        }
    }
}

/// 单轴速度的标量卡尔曼滤波，按实际帧间隔增加过程噪声，短帧间隔时降低差分噪声的影响。
#[derive(Clone, Copy)]
struct Velocity {
    mean: f32,
    variance: f32,
}
impl Default for Velocity {
    fn default() -> Self {
        Self {
            mean: 0.,
            variance: 4.,
        }
    }
}
impl Velocity {
    fn update(&mut self, delta: f32, seconds: f32, size: f32) {
        let dt = seconds.clamp(0.02, 0.5);
        let predicted = self.variance + dt * size * size * 80.;
        let noise = (0.06 * size / dt).powi(2);
        let gain = predicted / (predicted + noise);
        self.mean += gain * (delta / dt - self.mean);
        self.variance = (1. - gain) * predicted;
    }
}
/// 中心、宽和高独立估计，遮挡时最多外推一个框的距离。
#[derive(Default)]
pub struct Motion {
    velocity: [Velocity; 4],
    votes: VecDeque<(Instant, f32)>,
    misses: u8,
    pub hits: u32,
    pub since: Option<Instant>,
}
fn rect(d: &Detection) -> [f32; 4] {
    let (x, y) = d.center();
    [x, y, d.x2 - d.x1, d.y2 - d.y1]
}
impl Motion {
    pub fn cost(&self, prev: &Detection, next: &Detection, dt: Duration) -> Option<f32> {
        if dt > Duration::from_millis(1500) {
            return None;
        }
        let a = rect(prev);
        let b = rect(next);
        let mut cost = 0.;
        for i in 0..4 {
            let size = a[2 + i % 2].max(0.01);
            let prediction =
                (self.velocity[i].mean * dt.as_secs_f32().min(0.28)).clamp(-size, size);
            cost += ((b[i] - a[i] - prediction) / size).powi(2);
        }
        let overlap = iou(prev, next);
        (cost < 1.15 || overlap > 0.45).then_some(cost.min(1.15) + 1. - overlap)
    }
    pub fn observe(&mut self, prev: &Detection, next: &Detection, dt: Duration) -> bool {
        let a = rect(prev);
        let b = rect(next);
        for i in 0..4 {
            self.velocity[i].update(b[i] - a[i], dt.as_secs_f32(), a[2 + i % 2].max(0.01));
        }
        iou(prev, next) < 0.65
    }
    /// 近期高质量帧权重更高。清晰的不匹配直接否决，低质帧只能短暂延续已确认轨迹。
    pub fn hold(&mut self, now: Instant, result: OwnerMatch, q: Quality) -> bool {
        let vote = match (result, q) {
            (OwnerMatch::Confirmed, Quality::High) => 1.,
            (OwnerMatch::Confirmed, Quality::Medium) => 0.6,
            (OwnerMatch::Mismatch, Quality::High) => -1.,
            (OwnerMatch::Mismatch, Quality::Medium) => -0.5,
            _ => 0.,
        };
        self.misses = if vote < 0. {
            self.misses.saturating_add(1)
        } else if vote > 0. {
            0
        } else {
            self.misses
        };
        self.votes
            .retain(|(t, _)| now.duration_since(*t) <= Duration::from_millis(2200));
        if vote != 0. && self.votes.len() == 10 {
            self.votes.pop_front();
        }
        if vote != 0. {
            self.votes.push_back((now, vote));
        }
        let score = self
            .votes
            .iter()
            .map(|(at, v)| v / (1. + now.duration_since(*at).as_secs_f32()))
            .sum::<f32>();
        vote > -1. && self.misses < 2 && score > 0.
    }
    pub fn evidence(&mut self, now: Instant, unknown: bool) {
        if unknown {
            self.hits = self.hits.saturating_add(1);
            self.since.get_or_insert(now);
        } else {
            self.hits = 0;
            self.since = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn face(x: f32) -> Detection {
        Detection {
            x1: x,
            x2: x + 0.15,
            y1: 0.25,
            y2: 0.55,
            score: 0.97,
            points: sface::TEMPLATE,
            in_roi: true,
        }
    }
    #[test]
    fn predicts_fast_movement_but_expires() {
        let mut m = Motion::default();
        let dt = Duration::from_millis(65);
        assert!(m.observe(&face(0.1), &face(0.22), dt));
        assert!(m.cost(&face(0.22), &face(0.405), dt).is_some());
        assert!(m.cost(&face(0.22), &face(0.8), dt).is_none());
        assert!(
            m.cost(&face(0.22), &face(0.22), Duration::from_secs(2))
                .is_none()
        );
    }
    #[test]
    fn clear_mismatch_overrides_history() {
        let mut m = Motion::default();
        let now = Instant::now();
        for _ in 0..12 {
            m.hold(now, OwnerMatch::Confirmed, Quality::High);
        }
        assert!(m.hold(now, OwnerMatch::Mismatch, Quality::Low));
        assert!(m.hold(now, OwnerMatch::Mismatch, Quality::Medium));
        assert!(!m.hold(now, OwnerMatch::Mismatch, Quality::Medium));
        m.hold(now, OwnerMatch::Confirmed, Quality::High);
        assert!(!m.hold(now, OwnerMatch::Mismatch, Quality::High));
        assert!(!m.hold(
            now + Duration::from_secs(3),
            OwnerMatch::Uncertain,
            Quality::Low
        ));
    }
    #[test]
    fn dark_and_relaxed_samples_never_pass_archive_gate() {
        assert_eq!(
            Quality::assess(&face(0.), &vec![0; 112 * 112 * 3], true),
            Quality::Low
        );
        let rgb: Vec<_> = (0..112 * 112 * 3).map(|i| (i % 251) as u8).collect();
        assert_ne!(Quality::assess(&face(0.), &rgb, false), Quality::High);
    }
}
