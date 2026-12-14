use std::f32::consts::TAU;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Duration;

use rodio::{OutputStream, Sink, Source};

pub struct MechaAudioEngine {
    volume: f32,
    pub custom: Option<Arc<[u8]>>,
    muted_abort: Arc<AtomicBool>,
}

impl MechaAudioEngine {
    pub fn new(volume: f32) -> Self {
        Self {
            custom: None,
            volume: volume.clamp(0.0, 1.0),
            muted_abort: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn update_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
    }

    pub fn fade_out_abort(&self) {
        self.muted_abort.store(true, Ordering::SeqCst);
    }

    pub fn reset_abort(&mut self) {
        self.muted_abort = Arc::new(AtomicBool::new(false));
    }

    pub fn play_armor_impact(&self) {
        if let Some(data) = self.custom.clone() {
            let volume = self.volume;
            let abort = self.muted_abort.clone();
            if volume > 0.0 {
                std::thread::spawn(move || {
                    if let Ok(decoder) = rodio::Decoder::new(std::io::Cursor::new(data)) {
                        play_source_blocking(decoder.convert_samples::<f32>(), volume, abort);
                    }
                });
            }
            return;
        }
        self.spawn_synth(SweepWave::new(115.0, 38.0, 0.42, 0.35), 1.0);
    }

    pub fn play_turbine_charge(&self) {
        self.spawn_synth(SweepWave::new(65.0, 310.0, 0.95, 0.28), 0.9);
    }

    pub fn play_step_lock(&self, index: usize, total: usize) {
        let ratio = if total == 0 {
            0.0
        } else {
            (index as f32 / total as f32).clamp(0.0, 1.0)
        };
        let freq = 620.0 + ratio * 520.0;
        self.spawn_synth(SweepWave::new(freq, freq * 1.18, 0.14, 0.25), 0.85);
    }

    pub fn play_dock_whoosh(&self) {
        self.spawn_synth(SweepWave::new(480.0, 1280.0, 0.26, 0.26), 0.9);
    }

    pub fn play_systems_online(&self) {
        if self.custom.is_some() {
            self.fade_out_abort();
            return;
        }
        for (freq, delay_ms) in [(440.0, 0u64), (659.25, 70), (880.0, 140)] {
            let vol = self.volume;
            let abort = self.muted_abort.clone();
            if vol <= 0.001 {
                return;
            }
            std::thread::spawn(move || {
                if delay_ms > 0 {
                    std::thread::sleep(Duration::from_millis(delay_ms));
                }
                if abort.load(Ordering::SeqCst) {
                    return;
                }
                play_source_blocking(SweepWave::new(freq, freq, 0.45, 0.22), vol, abort);
            });
        }
    }

    fn spawn_synth(&self, wave: SweepWave, gain: f32) {
        if self.custom.is_some() {
            return;
        }
        let vol = (self.volume * gain).clamp(0.0, 1.0);
        if vol <= 0.001 || self.muted_abort.load(Ordering::SeqCst) {
            return;
        }
        let abort = self.muted_abort.clone();
        std::thread::spawn(move || {
            play_source_blocking(wave, vol, abort);
        });
    }
}

fn play_source_blocking(
    wave: impl Source<Item = f32> + Send + 'static,
    volume: f32,
    abort: Arc<AtomicBool>,
) {
    let Ok((_stream, handle)) = OutputStream::try_default() else {
        return;
    };
    let Ok(sink) = Sink::try_new(&handle) else {
        return;
    };
    sink.set_volume(volume);
    sink.append(wave);

    while !sink.empty() {
        if abort.load(Ordering::SeqCst) {
            for step in (0..5).rev() {
                sink.set_volume(volume * (step as f32 / 5.0));
                std::thread::sleep(Duration::from_millis(30));
            }
            sink.stop();
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

struct SweepWave {
    sample_rate: u32,
    start_freq: f32,
    end_freq: f32,
    total_samples: usize,
    current_sample: usize,
    phase: f32,
    amp: f32,
}

impl SweepWave {
    fn new(start_freq: f32, end_freq: f32, duration_secs: f32, amp: f32) -> Self {
        let sample_rate = 44_100;
        Self {
            sample_rate,
            start_freq,
            end_freq,
            total_samples: (duration_secs * sample_rate as f32) as usize,
            current_sample: 0,
            phase: 0.0,
            amp,
        }
    }
}

impl Iterator for SweepWave {
    type Item = f32;

    fn next(&mut self) -> Option<Self::Item> {
        if self.current_sample >= self.total_samples {
            return None;
        }
        let t = self.current_sample as f32 / self.total_samples as f32;
        let freq = self.start_freq + (self.end_freq - self.start_freq) * t;
        self.phase += TAU * freq / self.sample_rate as f32;

        let env = if t < 0.06 {
            t / 0.06
        } else {
            (1.0 - t).powf(1.4)
        };
        let sample = (self.phase.sin() * 0.75 + (self.phase * 2.0).sin() * 0.25) * env * self.amp;
        self.current_sample += 1;
        Some(sample)
    }
}

impl Source for SweepWave {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> u16 {
        1
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn total_duration(&self) -> Option<Duration> {
        Some(Duration::from_secs_f32(
            self.total_samples as f32 / self.sample_rate as f32,
        ))
    }
}
