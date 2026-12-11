use lumi_core::config::MAX_SPECTRUM_BARS;

use crate::config::VisualizerConfig;

/// 浮光沙丘粒子实体
#[derive(Debug, Clone, Copy)]
pub struct DuneParticle {
    /// 归一化 X 坐标 (0.0 ~ 1.0)
    pub x: f32,
    /// 归一化距底边高度 (0.0 ~ 1.0)
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub radius: f32,
    pub alpha: f32,
    pub phase: f32,
}

/// 频谱实时物理状态机（负责快起慢落阻尼、峰值标下落、静音呼吸态、粒子驱动）
#[derive(Debug, Clone)]
pub struct BorderlessState {
    /// 平滑后的频段能量（0.0 ~ 1.0）
    pub bars: Vec<f32>,
    /// 峰值标高度（用于 MinimalBars 浮动横条）
    pub peaks: Vec<f32>,
    /// 峰值标下落速度
    pub peak_velocities: Vec<f32>,
    /// 整体低/中/高频能量摘要（用于呼吸光晕带与丝带）
    pub bass_energy: f32,
    pub mid_energy: f32,
    pub high_energy: f32,
    /// 累计运行时间（秒）
    pub elapsed_secs: f32,
    /// 连续静音时长（秒），用于平滑切入呼吸态
    pub silence_secs: f32,
    /// 粒子池（用于 DuneParticles）
    pub particles: Vec<DuneParticle>,
}

impl BorderlessState {
    pub fn new(bar_count: usize) -> Self {
        let count = bar_count.clamp(8, MAX_SPECTRUM_BARS as usize);
        let mut particles = Vec::with_capacity(48);
        for i in 0..48 {
            let t = i as f32 / 48.0;
            // 确定性伪随机分布，避免引入额外 rand 依赖
            let hash = ((i as f32 * 12.9898).sin() * 43_758.547).fract().abs();
            particles.push(DuneParticle {
                x: t,
                y: hash * 0.45,
                vx: (hash - 0.5) * 0.015,
                vy: 0.03 + hash * 0.06,
                radius: 1.6 + hash * 3.0,
                alpha: 0.25 + hash * 0.65,
                phase: hash * std::f32::consts::TAU,
            });
        }

        Self {
            bars: vec![0.0; count],
            peaks: vec![0.0; count],
            peak_velocities: vec![0.0; count],
            bass_energy: 0.0,
            mid_energy: 0.0,
            high_energy: 0.0,
            elapsed_secs: 0.0,
            silence_secs: 0.0,
            particles,
        }
    }

    /// 调整柱数时保持状态安全
    pub fn ensure_bar_count(&mut self, bar_count: usize) {
        let target = bar_count.clamp(8, MAX_SPECTRUM_BARS as usize);
        if self.bars.len() != target {
            self.bars.resize(target, 0.0);
            self.peaks.resize(target, 0.0);
            self.peak_velocities.resize(target, 0.0);
        }
    }

    /// 每帧更新：输入来自 `lumi-audio` 的归一化 FFT 频段数组 (`0.0..=1.0`) 与帧间隔 `dt`
    pub fn update(&mut self, raw_bins: &[f32], dt: f32, config: &VisualizerConfig) {
        let dt = if dt.is_finite() { dt.clamp(0.001, 0.1) } else { 0.04 };
        self.elapsed_secs += dt;
        self.ensure_bar_count(config.bar_count);

        let n = self.bars.len();
        let raw_peak = raw_bins.iter().copied().fold(0.0_f32, f32::max);
        let is_silent = raw_peak < 0.008;

        if is_silent {
            self.silence_secs = (self.silence_secs + dt).min(10.0);
        } else {
            self.silence_secs = 0.0;
        }

        // 快起慢落系数（与帧率无关的指数平滑）
        let attack = 1.0 - (-dt * 28.0).exp();
        let decay = 1.0 - (-dt * 7.5).exp();

        let mut bass_acc = 0.0_f32;
        let mut mid_acc = 0.0_f32;
        let mut high_acc = 0.0_f32;
        let bass_end = (n / 4).max(1);
        let mid_end = (n * 2 / 3).max(bass_end + 1);

        for i in 0..n {
            let norm_x = i as f32 / (n.saturating_sub(1).max(1)) as f32;
            let sampled = if raw_bins.is_empty() {
                0.0
            } else {
                // 对称或线性重采样：将 raw_bins 映射到 bar_count
                let pos = norm_x * (raw_bins.len() - 1) as f32;
                let idx0 = pos.floor() as usize;
                let idx1 = (idx0 + 1).min(raw_bins.len() - 1);
                let frac = pos - idx0 as f32;
                raw_bins[idx0] * (1.0 - frac) + raw_bins[idx1] * frac
            };

            // 静音呼吸态：柔和的低频正弦涟漪，保持桌面生命力
            let idle_wave = if is_silent && config.idle_breathing {
                let breathe = ((self.elapsed_secs * 1.15 + norm_x * 4.2).sin() * 0.5 + 0.5) * 0.065
                    + ((self.elapsed_secs * 0.65 - norm_x * 2.5).cos() * 0.5 + 0.5) * 0.035;
                let fade_in = (self.silence_secs * 0.8).clamp(0.0, 1.0);
                breathe * fade_in
            } else {
                0.0
            };

            let target = (sampled * config.sensitivity + idle_wave).clamp(0.0, 1.0);
            let current = self.bars[i];
            let factor = if target > current { attack } else { decay };
            let next_val = current + (target - current) * factor;
            self.bars[i] = next_val;

            // 峰值标重力物理：上升瞬间跟进，下落平滑加速
            if next_val >= self.peaks[i] {
                self.peaks[i] = next_val;
                self.peak_velocities[i] = 0.0;
            } else {
                self.peak_velocities[i] += 0.95 * dt;
                self.peaks[i] = (self.peaks[i] - self.peak_velocities[i] * dt).max(next_val);
            }

            if i < bass_end {
                bass_acc += next_val;
            } else if i < mid_end {
                mid_acc += next_val;
            } else {
                high_acc += next_val;
            }
        }

        let b_target = bass_acc / bass_end as f32;
        let m_target = mid_acc / (mid_end - bass_end).max(1) as f32;
        let h_target = high_acc / (n - mid_end).max(1) as f32;

        let e_smooth = 1.0 - (-dt * 10.0).exp();
        self.bass_energy += (b_target - self.bass_energy) * e_smooth;
        self.mid_energy += (m_target - self.mid_energy) * e_smooth;
        self.high_energy += (h_target - self.high_energy) * e_smooth;

        // 更新沙丘粒子物理
        let boost = 1.0 + self.bass_energy * 2.6;
        for p in &mut self.particles {
            p.x += p.vx * dt;
            p.y += p.vy * boost * dt;
            p.phase += dt * 2.0;

            if p.x < 0.0 {
                p.x += 1.0;
            } else if p.x > 1.0 {
                p.x -= 1.0;
            }

            if p.y > 0.95 {
                p.y = 0.02;
            }
        }
    }

    /// 水平边缘羽化权重（0.0 在最左/最右端，1.0 在中心安全区），实现 100% 无界融入壁纸
    pub fn edge_feather_weight(norm_x: f32, feather_ratio: f32) -> f32 {
        if feather_ratio <= 0.0 {
            return 1.0;
        }
        let ratio = feather_ratio.min(0.4);
        let dist = norm_x.min(1.0 - norm_x);
        if dist >= ratio {
            1.0
        } else {
            // Smoothstep 曲线，避免生硬切边
            let t = (dist / ratio).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_core::config::Visualizer;

    #[test]
    fn audio_attack_and_gravity_peak_decay_use_the_configured_band_count() {
        let config = Visualizer {
            style: "minimal_bars".into(),
            bar_count: 8,
            idle_breathing: false,
            ..Default::default()
        };
        let config = VisualizerConfig::from_core(&config).unwrap();
        let mut state = BorderlessState::new(config.bar_count);
        state.update(&[1.0; 64], 0.04, &config);
        let peak = state.peaks[0];
        assert_eq!(state.bars.len(), 8);
        assert!(peak > 0.5);
        state.update(&[], 0.04, &config);
        assert!(state.peaks[0] < peak && state.peaks[0] > state.bars[0]);
    }

    #[test]
    fn quiet_breathing_and_edge_feather_are_independently_controlled() {
        let config = Visualizer { style: "breathing_halo".into(), ..Default::default() };
        let config = VisualizerConfig::from_core(&config).unwrap();
        let mut state = BorderlessState::new(config.bar_count);
        for _ in 0..10 {
            state.update(&[], 0.04, &config);
        }
        assert!(state.bars.iter().any(|&bar| bar > 0.0));
        assert_eq!(BorderlessState::edge_feather_weight(0.0, 0.0), 1.0);
        assert_eq!(BorderlessState::edge_feather_weight(0.0, 0.14), 0.0);
        assert_eq!(BorderlessState::edge_feather_weight(0.5, 0.14), 1.0);
    }
}
