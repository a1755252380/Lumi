//! 仅显式运行时播放短促低电平测试音，不修改系统音量，也不保存录音。
#[test]
fn missing_source_waits_and_never_follows_system_mix() -> Result<()> {
    let name = format!("lumi-missing-{}.exe", std::process::id());
    let (tx, rx) = std::sync::mpsc::channel();
    let worker =
        LoopbackCapture::configured(name.clone(), "balanced".into(), false, move |event| {
            let _ = tx.send(event);
        })?;
    assert!(matches!(
        rx.recv_timeout(Duration::from_secs(3)),
        Ok(lumi_core::event::LumiEvent::SpectrumIdle)
    ));
    let view = Preview::open(std::process::id(), &name, false).unwrap();
    assert_eq!(view.read(), Some((preview::WAITING, [0.0; 64])));
    worker.reconnect();
    assert!(matches!(
        rx.recv_timeout(Duration::from_millis(150)),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
    ));
    Ok(())
}

use super::*;
use std::{
    io::{Read, Write},
    process::{Command, Stdio},
};
use windows::{
    Win32::Media::Audio::{PlaySoundW, SND_MEMORY, SND_NODEFAULT},
    core::PCWSTR,
};

fn play(hz: f32) {
    const COUNT: u32 = 12000;
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + COUNT * 2).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(48000u32.to_le_bytes());
    wav.extend(96000u32.to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend((COUNT * 2).to_le_bytes());
    for i in 0..COUNT {
        let ramp = i.min(COUNT - i).min(480) as f32 / 480.0;
        let sample = (std::f32::consts::TAU * hz * i as f32 / 48000.0).sin() * 240.0 * ramp;
        wav.extend((sample as i16).to_le_bytes());
    }
    // SAFETY: SND_MEMORY 按 WAV 字节解释地址，同步返回前缓冲区有效。
    assert!(
        unsafe {
            PlaySoundW(
                PCWSTR(wav.as_ptr().cast()),
                None,
                SND_MEMORY | SND_NODEFAULT,
            )
        }
        .as_bool()
    );
}

#[test]
#[ignore = "需要实际播放设备，会播放两段 250 ms 低电平测试音"]
fn isolates_child_audio() -> Result<()> {
    const KEY: &str = "LUMI_LOOPBACK_CHILD";
    if std::env::var_os(KEY).is_some() {
        if std::io::stdin().read_exact(&mut [0]).is_ok() {
            play(440.0);
        }
        return Ok(());
    }
    struct ChildGuard(Option<std::process::Child>);
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            if let Some(mut child) = self.0.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
    let _com = ComApartment::initialize()?;
    let mut child_guard = ChildGuard(Some(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "loopback::live_test::isolates_child_audio",
            ])
            .env(KEY, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
    ));
    let child_id = child_guard.0.as_ref().unwrap().id();
    let control = Control {
        wake: Event::new()?,
        stop: AtomicBool::new(false),
        reconnect: AtomicBool::new(false),
    };
    let stream = AudioStream::application(child_id, &control)?;
    let mut analyzer = SpectrumAnalyzer::default();
    let mut measure = || -> Result<(usize, f32)> {
        let until = Instant::now() + Duration::from_millis(600);
        let mut peak = (0, 0.0);
        while Instant::now() < until {
            stream.drain(&mut analyzer, &control)?;
            for (index, &value) in analyzer.bars().iter().enumerate() {
                if value > peak.1 {
                    peak = (index, value);
                }
            }
            thread::sleep(Duration::from_millis(5));
        }
        Ok(peak)
    };
    let other = thread::spawn(|| play(880.0));
    let background = measure()?;
    other.join().unwrap();
    child_guard
        .0
        .as_mut()
        .unwrap()
        .stdin
        .take()
        .unwrap()
        .write_all(&[1])
        .unwrap();
    let target = measure()?;
    assert!(child_guard.0.take().unwrap().wait().unwrap().success());
    println!("background={background:?}, target={target:?}");
    assert_eq!(background.1, 0.0);
    assert!((28..=30).contains(&target.0) && target.1 > 0.08);
    Ok(())
}
