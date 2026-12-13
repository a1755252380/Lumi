//! 确定性回放，只测分析器响应和计算耗时。无需扬声器，不写入录音。
use lumi_audio::spectrum::{DEFAULT_FFT_SIZE, SpectrumAnalyzer};
use std::{f32::consts::TAU, time::Instant};

fn main() {
    println!("rate,bpm,dbfs,onset_p95_ms,compute_p95_us,peak,between_beats");
    for rate in [44100, 48000, 96000] {
        let hop = rate as usize / 60;
        for bpm in [90, 120, 160] {
            for db in [-36, -18, -6] {
                let mut analyzer = SpectrumAnalyzer::new(rate, DEFAULT_FFT_SIZE);
                let amplitude = 10f32.powf(db as f32 / 20.0);
                let period = rate as usize * 60 / bpm;
                let mut input = vec![0.0; hop];
                let mut times = Vec::new();
                let mut starts = Vec::new();
                let mut peak = 0.0f32;
                let mut floor = 0.0f32;
                let mut last = None;
                let mut previous = 0.0;
                for frame in 0..(period * 100 / hop) {
                    let pos = frame * hop;
                    for (j, s) in input.iter_mut().enumerate() {
                        let t = ((pos + j) % period) as f32 / rate as f32;
                        *s = if t < 0.08 {
                            amplitude * (TAU * 82.0 * t).sin()
                        } else {
                            0.0
                        };
                    }
                    let start = Instant::now();
                    analyzer.push_samples(&input);
                    times.push(start.elapsed().as_nanos());
                    let level = analyzer.bars().iter().copied().fold(0.0, f32::max);
                    let beat = (pos + hop - 1) / period;
                    if (pos + hop - 1) % period < hop {
                        floor = previous;
                    }
                    previous = level;
                    if beat > 0 && last != Some(beat) && level > floor + 0.08 {
                        starts.push((pos + hop - beat * period) as f32 * 1000.0 / rate as f32);
                        last = Some(beat);
                    }

                    peak = peak.max(level);
                }
                times.sort_unstable();
                starts.sort_by(f32::total_cmp);
                let p95 = starts.get(94).copied().unwrap_or(f32::NAN);
                println!(
                    "{rate},{bpm},{db},{p95:.2},{:.2},{peak:.3},{floor:.3}",
                    times[times.len() * 95 / 100] as f64 / 1000.0
                );
            }
        }
    }
}
