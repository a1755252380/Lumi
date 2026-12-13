use lumi_core::config::MAX_SPECTRUM_BARS;

use crate::config::VisualizerConfig;

/// 缩减柱数时覆盖全部频段，保留每组最强的音符。加密时只插值，不制造新峰值。
pub(crate) fn sample_band(bins: &[f32], index: usize, count: usize) -> f32 {
    if bins.is_empty() {
        return 0.0;
    }
    if count <= bins.len() {
        let start = index * bins.len() / count;
        let end = (index + 1) * bins.len() / count;
        return bins[start..end].iter().copied().fold(0.0, f32::max);
    }
    let pos = index as f32 * (bins.len() - 1) as f32 / (count - 1) as f32;
    let left = pos as usize;
    let right = (left + 1).min(bins.len() - 1);
    bins[left] + (bins[right] - bins[left]) * pos.fract()
}

/// 分层阻尼让各条曲线对同一瞬态产生不同的响应。
#[derive(Debug, Clone)]
pub struct BorderlessState {
    /// 平滑后的频段能量（0.0 ~ 1.0）
    pub bars: Vec<f32>,
    /// 峰值标高度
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
    pub trails: [Vec<f32>; 6],
}

impl BorderlessState {
    pub fn new(bar_count: usize) -> Self {
        let count = bar_count.clamp(8, MAX_SPECTRUM_BARS as usize);
        Self {
            bars: vec![0.0; count],
            peaks: vec![0.0; count],
            peak_velocities: vec![0.0; count],
            bass_energy: 0.0,
            mid_energy: 0.0,
            high_energy: 0.0,
            elapsed_secs: 0.0,
            silence_secs: 0.0,
            trails: std::array::from_fn(|_| vec![0.0; count]),
        }
    }

    /// 调整柱数时保持状态安全
    pub fn ensure_bar_count(&mut self, bar_count: usize) {
        let target = bar_count.clamp(8, MAX_SPECTRUM_BARS as usize);
        if self.bars.len() != target {
            self.bars.resize(target, 0.0);
            for layer in &mut self.trails {
                layer.resize(target, 0.0);
            }
            self.peaks.resize(target, 0.0);
            self.peak_velocities.resize(target, 0.0);
        }
    }

    /// 每帧更新：输入来自 `lumi-audio` 的归一化 FFT 频段数组 (`0.0..=1.0`) 与帧间隔 `dt`
    pub fn update(&mut self, raw_bins: &[f32], dt: f32, config: &VisualizerConfig) {
        let dt = if dt.is_finite() {
            dt.clamp(0.001, 0.1)
        } else {
            0.04
        };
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
        let decay = 1.0 - (1.0 - config.damping_decay).powf(dt * 60.0);

        let mut bass_acc = 0.0_f32;
        let mut mid_acc = 0.0_f32;
        let mut high_acc = 0.0_f32;
        let bass_end = (n / 4).max(1);
        let mid_end = (n * 2 / 3).max(bass_end + 1);

        for i in 0..n {
            let norm_x = i as f32 / (n.saturating_sub(1).max(1)) as f32;
            let sampled = sample_band(raw_bins, i, n);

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

        for (i, layer) in self.trails.iter_mut().enumerate() {
            let response = 1.0 - (-dt / (0.05 + i as f32 * 0.065)).exp();
            for (value, target) in layer.iter_mut().zip(&self.bars) {
                *value += (target - *value) * response;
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
    fn every_input_band_reaches_the_display() {
        for count in [8, 16, 31, 48, 64, 128, 256] {
            for band in 0..64 {
                let mut bins = [0.0; 64];
                bins[band] = 1.0;
                let peak = (0..count)
                    .map(|i| sample_band(&bins, i, count))
                    .fold(0.0, f32::max);
                assert!(peak >= 0.5, "band {band}, count {count}");
            }
        }
    }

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
        let config = Visualizer {
            style: "breathing_halo".into(),
            ..Default::default()
        };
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
