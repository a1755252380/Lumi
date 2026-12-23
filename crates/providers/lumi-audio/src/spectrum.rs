use std::{f32::consts::TAU, sync::Arc};

use realfft::{RealFftPlanner, RealToComplex, num_complex::Complex32};

pub const BAND_COUNT: usize = 64;
pub const DEFAULT_FFT_SIZE: usize = 2048;
const FRAME_RATE: usize = 60;
const MIN_HZ: f32 = 20.0;
const MAX_HZ: f32 = 16_000.0;
const SILENCE_RMS_SQUARED: f64 = 0.001 * 0.001;
const MAX_DETAIL_GAIN: f32 = 1.45;
const PEAK_GRAVITY: f32 = 5.0;

struct Band {
    first: usize,
    end: usize,
    center_bin: f32,
    boost_db: f32,
    in_range: bool,
}

impl Band {
    fn new(index: usize, bin_hz: f32, bins: usize, nyquist: f32) -> Self {
        let boundary = |index: f32| MIN_HZ * (MAX_HZ / MIN_HZ).powf(index / BAND_COUNT as f32);
        let lo = boundary(index as f32);
        let hi = boundary((index + 1) as f32);
        let center = (lo * hi).sqrt();
        let first = ((lo / bin_hz).ceil() as usize).clamp(1, bins);
        let end = if index + 1 == BAND_COUNT {
            (MAX_HZ / bin_hz).floor() as usize + 1
        } else {
            (hi / bin_hz).ceil() as usize
        }
        .min(bins);
        Self {
            first,
            end,
            center_bin: (center / bin_hz).clamp(1.0, (bins - 1) as f32),
            boost_db: (2.0 * (center / 1000.0).log2()).clamp(0.0, 8.0),
            in_range: lo <= nyquist,
        }
    }

    fn level(&self, bins: &[Complex32], scale: f32) -> f32 {
        if !self.in_range {
            return 0.0;
        }
        let power = if self.first < self.end {
            bins[self.first..self.end]
                .iter()
                .map(Complex32::norm_sqr)
                .fold(0.0, f32::max)
        } else {
            // The lowest log bands can be narrower than an FFT bin.
            let left = self.center_bin as usize;
            let mix = self.center_bin.fract();
            let a = bins[left].norm_sqr();
            let b = bins[(left + 1).min(bins.len() - 1)].norm_sqr();
            a + (b - a) * mix
        };
        let db = 10.0 * (power * scale * scale).max(f32::MIN_POSITIVE).log10() + self.boost_db;
        ((db + 60.0) / 68.0).clamp(0.0, 1.0)
    }
}

/// An allocation-free, approximately 60 Hz spectrum analyzer after construction.
pub struct SpectrumAnalyzer {
    bass: Option<Bass>,
    response: (f32, f32),
    sample_rate: usize,
    hop: usize,
    ring: Vec<f32>,
    cursor: usize,
    window: Vec<f32>,
    amplitude_scale: f32,
    fft: Arc<dyn RealToComplex<f32>>,
    input: Vec<f32>,
    output: Vec<Complex32>,
    scratch: Vec<Complex32>,
    bands: [Band; BAND_COUNT],
    pending_frames: usize,
    pending_energy: f64,
    quiet_frames: usize,
    sleeping: bool,
    detail_gain: f32,
    bars: [f32; BAND_COUNT],
    peaks: [f32; BAND_COUNT],
    fall_speed: [f32; BAND_COUNT],
}

// 长窗只提取低频。短窗保留瞬态，两个 FFT 共用历史缓冲区。
struct Bass {
    fft: Arc<dyn RealToComplex<f32>>,
    input: Vec<f32>,
    output: Vec<Complex32>,
    scratch: Vec<Complex32>,
    window: Vec<f32>,
    scale: f32,
    bands: [Band; 20],
}
impl Bass {
    fn new(rate: f32, n: usize) -> Self {
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(n);
        let window: Vec<_> = (0..n)
            .map(|i| 0.5 - 0.5 * (TAU * i as f32 / (n - 1) as f32).cos())
            .collect();
        let output = fft.make_output_vec();
        let bands =
            std::array::from_fn(|i| Band::new(i, rate / n as f32, output.len(), rate / 2.0));
        Self {
            input: fft.make_input_vec(),
            scratch: fft.make_scratch_vec(),
            scale: 2.0 / window.iter().sum::<f32>(),
            window,
            output,
            fft,
            bands,
        }
    }
    fn blend(&mut self, samples: impl Iterator<Item = f32>, levels: &mut [f32; BAND_COUNT]) {
        for ((x, w), s) in self.input.iter_mut().zip(&self.window).zip(samples) {
            *x = s * w;
        }
        self.fft
            .process_with_scratch(&mut self.input, &mut self.output, &mut self.scratch)
            .expect("同一 FFT 计划的缓冲区");
        for (i, band) in self.bands.iter().enumerate() {
            let bass = band.level(&self.output, self.scale);
            let blend = ((20 - i) as f32 / 4.0).min(1.0);
            levels[i] += (bass.max(levels[i] * 0.58) - levels[i]) * blend;
        }
    }
}

impl Default for SpectrumAnalyzer {
    fn default() -> Self {
        Self::new(48_000, DEFAULT_FFT_SIZE)
    }
}

impl SpectrumAnalyzer {
    /// Creates an analyzer for `sample_rate` Hz and a window of `fft_size` samples.
    ///
    /// Panics if the rate is zero or the window has fewer than four samples.
    pub fn new(sample_rate: u32, fft_size: usize) -> Self {
        assert!(sample_rate > 0 && fft_size >= 4);
        let rate = sample_rate as f32;
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(fft_size);
        let input = fft.make_input_vec();
        let output = fft.make_output_vec();
        let scratch = fft.make_scratch_vec();
        let window: Vec<_> = (0..fft_size)
            .map(|index| 0.5 - 0.5 * (TAU * index as f32 / (fft_size - 1) as f32).cos())
            .collect();
        let amplitude_scale = 2.0 / window.iter().sum::<f32>();
        let bands = std::array::from_fn(|index| {
            Band::new(index, rate / fft_size as f32, output.len(), rate / 2.0)
        });
        Self {
            sample_rate: sample_rate as usize,
            hop: (sample_rate as usize / FRAME_RATE).max(1),
            ring: vec![
                0.0;
                if fft_size == DEFAULT_FFT_SIZE {
                    fft_size * 4
                } else {
                    fft_size
                }
            ],
            bass: (fft_size == DEFAULT_FFT_SIZE).then(|| Bass::new(rate, fft_size * 4)),
            response: (0.010, 0.115),
            cursor: 0,
            window,
            amplitude_scale,
            fft,
            input,
            output,
            scratch,
            bands,
            pending_frames: 0,
            pending_energy: 0.0,
            quiet_frames: 0,
            sleeping: false,
            detail_gain: 1.0,
            bars: [0.0; BAND_COUNT],
            peaks: [0.0; BAND_COUNT],
            fall_speed: [0.0; BAND_COUNT],
        }
    }

    /// Adds normalized mono samples and returns whether at least one frame was analyzed.
    pub fn push_samples(&mut self, samples: &[f32]) -> bool {
        self.push_iter(samples.iter().copied())
    }

    pub(crate) fn push_iter(&mut self, samples: impl Iterator<Item = f32>) -> bool {
        let mut updated = false;
        for sample in samples {
            let sample = if sample.is_finite() {
                sample.clamp(-1.0, 1.0)
            } else {
                0.0
            };
            self.ring[self.cursor] = sample;
            self.cursor += 1;
            if self.cursor == self.ring.len() {
                self.cursor = 0;
            }
            let sample = f64::from(sample);
            self.pending_energy += sample * sample;
            self.pending_frames += 1;
            if self.pending_frames == self.hop {
                updated |= self.analyze();
            }
        }
        updated
    }

    /// Advances the analyzer by a silent interval without allocating a zero buffer.
    pub fn push_silence(&mut self, mut frames: usize) -> bool {
        let mut updated = false;
        while frames != 0 && (!self.sleeping || self.pending_frames != 0) {
            let count = frames.min(self.hop - self.pending_frames);
            let len = self.ring.len();
            if count >= len {
                self.ring.fill(0.0);
            } else {
                let tail = count.min(len - self.cursor);
                self.ring[self.cursor..self.cursor + tail].fill(0.0);
                self.ring[..count - tail].fill(0.0);
            }
            self.cursor = (self.cursor + count % len) % len;
            self.pending_frames += count;
            frames -= count;
            if self.pending_frames == self.hop {
                updated |= self.analyze();
            }
        }
        updated
    }

    pub(crate) fn set_response(&mut self, name: &str) {
        self.response = match name {
            "soft" => (0.026, 0.2),
            "beat" => (0.005, 0.069),
            _ => (0.010, 0.115),
        };
    }

    pub fn bars(&self) -> &[f32; BAND_COUNT] {
        &self.bars
    }

    pub fn peaks(&self) -> &[f32; BAND_COUNT] {
        &self.peaks
    }

    pub fn is_sleeping(&self) -> bool {
        self.sleeping
    }

    pub(crate) fn needs_tick(&self) -> bool {
        !self.sleeping || self.pending_audible()
    }

    fn pending_audible(&self) -> bool {
        self.pending_energy >= SILENCE_RMS_SQUARED * self.hop as f64
    }

    fn analyze(&mut self) -> bool {
        let quiet = !self.pending_audible();
        self.pending_frames = 0;
        self.pending_energy = 0.0;

        if quiet {
            self.quiet_frames = self
                .quiet_frames
                .saturating_add(self.hop)
                .min(self.sample_rate);
            if self.sleeping {
                return false;
            }
        } else {
            self.quiet_frames = 0;
            self.sleeping = false;
        }
        // 短促鼓点可能恰好落在 Hann 窗末端。静音时继续分析到它经过窗中心，
        // 避免下一包无声时直接跳过整个峰值。
        let has_signal = !quiet || self.quiet_frames <= self.window.len() / 2;
        if has_signal {
            let samples = self.ring[self.cursor..]
                .iter()
                .chain(&self.ring[..self.cursor])
                .skip(self.ring.len() - self.window.len());
            for ((input, sample), window) in self.input.iter_mut().zip(samples).zip(&self.window) {
                *input = sample * window;
            }
            self.fft
                .process_with_scratch(&mut self.input, &mut self.output, &mut self.scratch)
                .expect("FFT buffers were allocated by the same plan");
        }

        let dt = self.hop as f32 / self.sample_rate as f32;
        let mut levels = if !has_signal {
            [0.0; BAND_COUNT]
        } else {
            self.bands
                .each_ref()
                .map(|band| band.level(&self.output, self.amplitude_scale))
        };
        if !quiet && let Some(bass) = &mut self.bass {
            bass.blend(
                self.ring[self.cursor..]
                    .iter()
                    .chain(&self.ring[..self.cursor])
                    .copied(),
                &mut levels,
            );
        }
        // 用整帧峰值统一补偿轻声段，保留频段间比例。弱信号不追增益，
        // 强拍到来时立即限制补偿，避免安静段之后的第一拍顶满。
        let strongest = levels.iter().copied().fold(0.0_f32, f32::max);
        // 接近静音门限的短音来不及触发慢增益。仅提升已通过门限的弱帧，
        // 全频段使用同一倍率，映射连续且单调，不抬高无声帧。
        let quiet_gain = 1.0 + (1.0 - strongest / 0.20).clamp(0.0, 1.0);
        let limit = if strongest > 0.08 {
            (0.68 / strongest).clamp(1.0, MAX_DETAIL_GAIN)
        } else {
            self.detail_gain
        };
        self.detail_gain += (limit - self.detail_gain) * (1.0 - (-dt / 0.45).exp());
        self.detail_gain = self.detail_gain.min(limit);
        let attack = 1.0 - (-dt / self.response.0).exp();
        let release = (-dt / self.response.1).exp();
        for (index, level) in levels.into_iter().enumerate() {
            let target = (level * self.detail_gain * quiet_gain).clamp(0.0, 1.0);
            let bar = &mut self.bars[index];
            *bar = if target > *bar {
                *bar + (target - *bar) * attack
            } else {
                // 显示层仍有阻尼。快速回落并消除尾部残值，避免相邻鼓点粘连。
                (target + (*bar - target) * release - dt * 0.16).max(target)
            };
            let (peak, speed) = (&mut self.peaks[index], &mut self.fall_speed[index]);
            if *bar >= *peak {
                *peak = *bar;
                *speed = 0.0;
            } else {
                *speed += PEAK_GRAVITY * dt;
                *peak = (*peak - *speed * dt).max(*bar);
            }
        }
        if self.quiet_frames >= self.sample_rate && self.peaks.iter().all(|&peak| peak == 0.0) {
            self.sleeping = true;
            self.detail_gain = 1.0;
            self.ring.fill(0.0);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn feed_sine(analyzer: &mut SpectrumAnalyzer, hz: f32) {
        analyzer.push_iter((0..RATE / 4).map(|i| 0.45 * (TAU * hz * i as f32 / RATE as f32).sin()));
    }

    fn loudest_band(analyzer: &SpectrumAnalyzer) -> usize {
        analyzer
            .bars()
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.total_cmp(b))
            .unwrap()
            .0
    }

    #[test]
    fn hit_at_end_of_packet_survives_the_window_edge() {
        let mut analyzer = SpectrumAnalyzer::default();
        analyzer.push_silence(analyzer.hop - 32);
        analyzer.push_samples(&[0.5; 32]);
        let first = analyzer.bars()[loudest_band(&analyzer)];
        analyzer.push_silence(analyzer.hop);
        assert!(analyzer.bars()[loudest_band(&analyzer)] > first + 0.2);
    }

    #[test]
    fn quiet_music_keeps_detail_and_beats_release_before_the_next_hit() {
        for rate in [44_100, 48_000, 96_000] {
            let mut analyzer = SpectrumAnalyzer::new(rate, DEFAULT_FFT_SIZE);
            let hop = analyzer.hop;
            let tone = |i: usize| (TAU * 440.0 * i as f32 / rate as f32).sin();
            let peak = |a: &SpectrumAnalyzer| a.bars()[loudest_band(a)];
            analyzer.push_iter((0..hop * 60).map(|i| 0.016 * tone(i)));
            let soft = peak(&analyzer);
            analyzer.push_silence(rate as usize);
            analyzer.push_iter((0..hop * 2).map(|i| 0.7 * tone(i)));
            let attack = peak(&analyzer);
            analyzer.push_iter((hop * 2..hop * 10).map(|i| 0.7 * tone(i)));
            let loud = peak(&analyzer);
            analyzer.push_silence(hop * 8);
            let tail = peak(&analyzer);
            println!("{rate}: soft={soft:.3} attack={attack:.3} loud={loud:.3} tail={tail:.3}");
            assert!(soft > 0.43 && soft < loud);
            assert!(attack > 0.64 && loud < 0.94);
            assert!(tail < loud * 0.5);
        }
    }

    #[test]
    fn presets_change_attack_and_release_without_changing_frequency() {
        let samples = [1.0; 800];
        let measures = ["soft", "balanced", "beat"].map(|name| {
            let mut analyzer = SpectrumAnalyzer::default();
            analyzer.set_response(name);
            analyzer.push_samples(&samples);
            let band = loudest_band(&analyzer);
            let attack = analyzer.bars()[band];
            feed_sine(&mut analyzer, 440.0);
            let index = loudest_band(&analyzer);
            analyzer.push_silence(800 * 8);
            (attack, index, analyzer.bars()[index])
        });
        for pair in measures.windows(2) {
            assert!(pair[0].0 < pair[1].0);
            assert_eq!(pair[0].1, pair[1].1);
            assert!(pair[0].2 > pair[1].2);
        }
    }

    #[test]
    fn bass_notes_are_ordered() {
        for rate in [44100, 48000, 96000] {
            let indices = [55.0, 82.0, 110.0].map(|hz| {
                let mut analyzer = SpectrumAnalyzer::new(rate, DEFAULT_FFT_SIZE);
                analyzer.push_iter(
                    (0..rate / 3).map(|i| 0.4 * (TAU * hz * i as f32 / rate as f32).sin()),
                );
                loudest_band(&analyzer)
            });
            assert!(
                indices[0] < indices[1] && indices[1] < indices[2],
                "{rate}: {indices:?}"
            );
        }
    }
    #[test]
    fn separates_440_hz_and_4000_hz_in_logarithmic_bands() {
        let mut low = SpectrumAnalyzer::new(RATE, DEFAULT_FFT_SIZE);
        let mut high = SpectrumAnalyzer::new(RATE, DEFAULT_FFT_SIZE);
        feed_sine(&mut low, 440.0);
        feed_sine(&mut high, 4000.0);
        let (lower, upper) = (loudest_band(&low), loudest_band(&high));
        assert!((28..=30).contains(&lower), "440 Hz: band {lower}");
        assert!((49..=51).contains(&upper), "4000 Hz: band {upper}");
        assert!(upper - lower >= 18);
        assert!(low.bars()[lower] > 0.6 && high.bars()[upper] > 0.6);
    }

    #[test]
    fn quiet_samples_clear_the_spectrum_after_one_second_and_audio_wakes_it() {
        let mut analyzer = SpectrumAnalyzer::default();
        feed_sine(&mut analyzer, 440.0);
        analyzer.push_silence(RATE as usize - analyzer.hop);
        assert!(!analyzer.is_sleeping());
        analyzer.push_samples(&[0.0; RATE as usize / FRAME_RATE * 2]);
        assert!(analyzer.is_sleeping());
        assert_eq!(*analyzer.bars(), [0.0; BAND_COUNT]);
        assert_eq!(*analyzer.peaks(), [0.0; BAND_COUNT]);
        assert!(!analyzer.push_silence(RATE as usize));
        feed_sine(&mut analyzer, 440.0);
        assert!(!analyzer.is_sleeping());
        assert!(analyzer.bars()[loudest_band(&analyzer)] > 0.6);
    }

    #[test]
    fn peak_caps_trail_the_bars_then_fall_to_zero() {
        let mut analyzer = SpectrumAnalyzer::default();
        feed_sine(&mut analyzer, 440.0);
        let band = loudest_band(&analyzer);
        let initial_peak = analyzer.peaks()[band];
        analyzer.push_silence(analyzer.hop * 6);
        assert!(analyzer.peaks()[band] > analyzer.bars()[band]);
        assert!(analyzer.peaks()[band] < initial_peak);
        analyzer.push_silence(RATE as usize);
        assert_eq!(analyzer.peaks()[band], 0.0);
    }

    #[test]
    fn a_short_packet_can_wake_the_analyzer_even_if_no_more_packets_arrive() {
        let mut analyzer = SpectrumAnalyzer::default();
        analyzer.push_silence(RATE as usize);
        assert!(!analyzer.needs_tick());
        analyzer.push_samples(&[0.5; 32]);
        assert!(analyzer.needs_tick());
        analyzer.push_silence(analyzer.hop - 32);
        assert!(!analyzer.is_sleeping());
    }

    #[test]
    fn quiet_time_is_reset_by_audible_audio() {
        let mut analyzer = SpectrumAnalyzer::default();
        analyzer.push_iter(std::iter::repeat_n(0.0005, RATE as usize * 3 / 4));
        assert!(!analyzer.is_sleeping());
        feed_sine(&mut analyzer, 440.0);
        analyzer.push_silence(RATE as usize / 2);
        assert!(!analyzer.is_sleeping());
    }

    #[test]
    fn output_stays_within_unit_range_across_quiet_to_loud_transients() {
        for preset in ["soft", "balanced", "beat"] {
            let mut analyzer = SpectrumAnalyzer::default();
            analyzer.set_response(preset);
            // 先喂弱音拉高 detail_gain，再突然接入满幅与异常采样，确保输出严格落在 [0.0, 1.0]。
            analyzer.push_iter((0..analyzer.hop * 40).map(|i| 0.015 * (TAU * 440.0 * i as f32 / RATE as f32).sin()));
            analyzer.push_samples(&[f32::NAN, f32::INFINITY, f32::NEG_INFINITY]);
            analyzer.push_iter((0..analyzer.hop * 10).map(|i| if i % 2 == 0 { 1.0 } else { -1.0 }));
            assert!(
                analyzer.bars().iter().all(|v| (0.0..=1.0).contains(v)),
                "{preset}: bars out of range"
            );
            assert!(
                analyzer.peaks().iter().all(|v| (0.0..=1.0).contains(v)),
                "{preset}: peaks out of range"
            );
        }
    }
}
