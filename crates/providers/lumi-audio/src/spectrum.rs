use std::{f32::consts::TAU, sync::Arc};

use realfft::{RealFftPlanner, RealToComplex, num_complex::Complex32};

pub const BAND_COUNT: usize = 64;
pub const DEFAULT_FFT_SIZE: usize = 2048;
const FRAME_RATE: usize = 60;
const MIN_HZ: f32 = 20.0;
const MAX_HZ: f32 = 16_000.0;
const SILENCE_RMS_SQUARED: f64 = 0.001 * 0.001;
const BAR_DECAY: f32 = 1.65;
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
    bars: [f32; BAND_COUNT],
    peaks: [f32; BAND_COUNT],
    fall_speed: [f32; BAND_COUNT],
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
            ring: vec![0.0; fft_size],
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
            let samples = self.ring[self.cursor..]
                .iter()
                .chain(&self.ring[..self.cursor]);
            for ((input, sample), window) in self.input.iter_mut().zip(samples).zip(&self.window) {
                *input = sample * window;
            }
            self.fft
                .process_with_scratch(&mut self.input, &mut self.output, &mut self.scratch)
                .expect("FFT buffers were allocated by the same plan");
        }

        let dt = self.hop as f32 / self.sample_rate as f32;
        let attack = 1.0 - (-dt / 0.024).exp();
        for (index, band) in self.bands.iter().enumerate() {
            let target = if quiet {
                0.0
            } else {
                band.level(&self.output, self.amplitude_scale)
            };
            let bar = &mut self.bars[index];
            *bar = if target > *bar {
                *bar + (target - *bar) * attack
            } else {
                (*bar - BAR_DECAY * dt).max(target)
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
}
