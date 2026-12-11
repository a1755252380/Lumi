use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{self, NonNull},
    slice,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use lumi_core::event::{LumiEvent, AudioFlow};
use windows::Win32::{
    Foundation::{E_INVALIDARG, HANDLE, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT},
    Media::{
        Audio::{
            AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator,
            MMDeviceEnumerator, WAVE_FORMAT_PCM, WAVEFORMATEX, WAVEFORMATEXTENSIBLE, eConsole,
            eRender,
        },
        KernelStreaming::{KSDATAFORMAT_SUBTYPE_PCM, WAVE_FORMAT_EXTENSIBLE},
        Multimedia::{KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT},
    },
    System::{
        Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree},
        Threading::{CreateEventW, SetEvent, WaitForSingleObject},
    },
};
use windows_core::{Error, Result};

use crate::{
    ComApartment,
    endpoints::{default_id, device_id},
    spectrum::{DEFAULT_FFT_SIZE, SpectrumAnalyzer},
};

const FRAME_INTERVAL: Duration = Duration::from_nanos(1_000_000_000 / 60);
const ACTIVE_POLL_MS: u32 = 16;
const IDLE_POLL_MS: u32 = 200;
const DEFAULT_ENDPOINT_CHECK_INTERVAL: Duration = Duration::from_secs(2);
const RETRY_MS: u32 = 1_000;
const SILENCE_AMPLITUDE: f32 = 0.001;

struct Event(OwnedHandle);

impl Event {
    fn new() -> Result<Self> {
        let handle = unsafe { CreateEventW(None, false, false, None)? };
        // CreateEventW returns a fresh handle whose lifetime is owned by this value.
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(handle.0) }))
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.0.as_raw_handle())
    }

    fn signal(&self) {
        let _ = unsafe { SetEvent(self.handle()) };
    }
}

struct Control {
    wake: Event,
    stop: AtomicBool,
    reconnect: AtomicBool,
}

impl Control {
    fn interrupted(&self) -> bool {
        self.stop.load(Ordering::Acquire) || self.reconnect.load(Ordering::Acquire)
    }
}

/// Captures the default render endpoint on one worker thread.
///
/// The callback runs on that worker and should forward events promptly. Create the
/// capture only when the visualizer is enabled. Call [Self::reconnect] when an
/// audio notification reports a change to the default render endpoint.
pub struct LoopbackCapture {
    control: Arc<Control>,
    worker: Option<JoinHandle<()>>,
}

impl LoopbackCapture {
    pub fn new(callback: impl FnMut(LumiEvent) + Send + 'static) -> Result<Self> {
        let control = Arc::new(Control {
            wake: Event::new()?,
            stop: AtomicBool::new(false),
            reconnect: AtomicBool::new(false),
        });
        let worker_control = Arc::clone(&control);
        let worker = thread::Builder::new()
            .name("aether-loopback".into())
            .spawn(move || {
                let mut output = Output::new(callback);
                if let Err(error) = capture_loop(&worker_control, &mut output) {
                    eprintln!("Unable to run WASAPI loopback capture: {error}");
                    if !worker_control.stop.load(Ordering::Acquire) {
                        output.idle();
                    }
                }
            })?;
        Ok(Self {
            control,
            worker: Some(worker),
        })
    }

    /// Interrupts the current wait so the worker can reopen the default render endpoint.
    pub fn reconnect(&self) {
        self.control.reconnect.store(true, Ordering::Release);
        self.control.wake.signal();
    }
}

impl Drop for LoopbackCapture {
    fn drop(&mut self) {
        self.control.stop.store(true, Ordering::Release);
        self.control.wake.signal();
        if let Some(worker) = self.worker.take()
            && worker.thread().id() != thread::current().id()
        {
            let _ = worker.join();
        }
    }
}

#[derive(Clone, Copy)]
enum Encoding {
    Float,
    Pcm16,
}

impl Encoding {
    fn bytes(self) -> usize {
        match self {
            Self::Float => 4,
            Self::Pcm16 => 2,
        }
    }

    fn sample(self, bytes: &[u8]) -> f32 {
        match self {
            Self::Float => f32::from_le_bytes(bytes.try_into().unwrap()),
            Self::Pcm16 => f32::from(i16::from_le_bytes(bytes.try_into().unwrap())) / 32768.0,
        }
    }
}

struct MixFormat(NonNull<WAVEFORMATEX>);

impl Drop for MixFormat {
    fn drop(&mut self) {
        unsafe { CoTaskMemFree(Some(self.0.as_ptr().cast())) };
    }
}

struct Format {
    encoding: Encoding,
    channels: usize,
    sample_rate: u32,
}

impl Format {
    fn parse(mix: &MixFormat) -> Result<Self> {
        let raw = mix.0.as_ptr();
        let format = unsafe { raw.read_unaligned() };
        let kind = match u32::from(format.wFormatTag) {
            WAVE_FORMAT_EXTENSIBLE
                if usize::from(format.cbSize)
                    >= size_of::<WAVEFORMATEXTENSIBLE>() - size_of::<WAVEFORMATEX>() =>
            {
                let subtype =
                    unsafe { raw.cast::<WAVEFORMATEXTENSIBLE>().read_unaligned() }.SubFormat;
                match subtype {
                    KSDATAFORMAT_SUBTYPE_IEEE_FLOAT => WAVE_FORMAT_IEEE_FLOAT,
                    KSDATAFORMAT_SUBTYPE_PCM => WAVE_FORMAT_PCM,
                    _ => 0,
                }
            }
            value => value,
        };
        let encoding = match (kind, format.wBitsPerSample) {
            (WAVE_FORMAT_IEEE_FLOAT, 32) => Encoding::Float,
            (WAVE_FORMAT_PCM, 16) => Encoding::Pcm16,
            _ => {
                return Err(Error::new(
                    E_INVALIDARG,
                    "Unsupported WASAPI loopback mix format",
                ));
            }
        };
        let channels = usize::from(format.nChannels);
        if channels == 0
            || format.nSamplesPerSec == 0
            || channels * encoding.bytes() != usize::from(format.nBlockAlign)
        {
            return Err(Error::new(
                E_INVALIDARG,
                "Invalid WASAPI loopback frame size or rate",
            ));
        }
        Ok(Self {
            encoding,
            channels,
            sample_rate: format.nSamplesPerSec,
        })
    }

    fn frames<'a>(&self, bytes: &'a [u8]) -> impl Iterator<Item = f32> + use<'a> {
        let encoding = self.encoding;
        let bytes_per_sample = encoding.bytes();
        let scale = 1.0 / self.channels as f32;
        bytes
            .chunks_exact(self.channels * bytes_per_sample)
            .map(move |frame| {
                frame
                    .chunks_exact(bytes_per_sample)
                    .map(|bytes| encoding.sample(bytes))
                    .sum::<f32>()
                    * scale
            })
    }

    // The data pointer must be a valid WASAPI packet unless flagged silent.
    unsafe fn analyze_packet(
        &self,
        analyzer: &mut SpectrumAnalyzer,
        data: *const u8,
        frames: u32,
        flags: u32,
    ) -> Result<bool> {
        if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
            return Ok(!analyzer.is_sleeping() && analyzer.push_silence(frames as usize));
        }
        let stride = self.channels * self.encoding.bytes();
        let len = (frames as usize)
            .checked_mul(stride)
            .filter(|&len| len <= isize::MAX as usize && !data.is_null())
            .ok_or_else(|| Error::new(E_INVALIDARG, "Invalid WASAPI capture buffer"))?;
        // GetBuffer provides this interleaved packet until ReleaseBuffer.
        let bytes = unsafe { slice::from_raw_parts(data, len) };
        if analyzer.is_sleeping()
            && !bytes
                .chunks_exact(self.encoding.bytes())
                .any(|sample| self.encoding.sample(sample).abs() >= SILENCE_AMPLITUDE)
        {
            return Ok(false);
        }
        Ok(analyzer.push_iter(self.frames(bytes)))
    }
}

struct AudioStream {
    endpoint_id: String,
    format: Format,
    capture: IAudioCaptureClient,
    client: IAudioClient,
}

#[derive(Default)]
struct Drain {
    received_packet: bool,
    analyzed_frame: bool,
}

impl AudioStream {
    fn open(enumerator: &IMMDeviceEnumerator) -> Result<Self> {
        unsafe {
            let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let endpoint_id = device_id(&device)?;
            let client: IAudioClient = device.Activate(CLSCTX_INPROC_SERVER, None)?;
            let mix = MixFormat(
                NonNull::new(client.GetMixFormat()?)
                    .ok_or_else(|| Error::new(E_INVALIDARG, "WASAPI returned no mix format"))?,
            );
            let format = Format::parse(&mix)?;
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                1_000_000,
                0,
                mix.0.as_ptr(),
                None,
            )?;
            let capture = client.GetService()?;
            client.Start()?;
            Ok(Self {
                endpoint_id,
                capture,
                client,
                format,
            })
        }
    }

    fn drain(&self, analyzer: &mut SpectrumAnalyzer, control: &Control) -> Result<Drain> {
        let mut drained = Drain::default();
        while !control.interrupted() && unsafe { self.capture.GetNextPacketSize()? } != 0 {
            let mut data = ptr::null_mut();
            let mut frames = 0;
            let mut flags = 0;
            unsafe {
                self.capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)?
            };
            if frames == 0 {
                break;
            }
            // Release each packet on this thread before returning or invoking the callback.
            let analyzed = unsafe { self.format.analyze_packet(analyzer, data, frames, flags) };
            let released = unsafe { self.capture.ReleaseBuffer(frames) };
            drained.received_packet = true;
            drained.analyzed_frame |= analyzed?;
            released?;
        }
        Ok(drained)
    }

    fn run(
        &self,
        enumerator: &IMMDeviceEnumerator,
        control: &Control,
        output: &mut Output<impl FnMut(LumiEvent)>,
    ) -> Result<()> {
        let mut analyzer = SpectrumAnalyzer::new(self.format.sample_rate, DEFAULT_FFT_SIZE);
        let mut last_poll = Instant::now();
        let mut next_endpoint_check = last_poll + DEFAULT_ENDPOINT_CHECK_INTERVAL;
        while !control.interrupted() {
            let wait_ms = if analyzer.needs_tick() {
                ACTIVE_POLL_MS
            } else {
                IDLE_POLL_MS
            };
            match unsafe { WaitForSingleObject(control.wake.handle(), wait_ms) } {
                WAIT_OBJECT_0 | WAIT_TIMEOUT => {}
                _ => return Err(Error::from_win32()),
            }
            if control.interrupted() {
                break;
            }
            let now = Instant::now();
            if now >= next_endpoint_check {
                next_endpoint_check = now + DEFAULT_ENDPOINT_CHECK_INTERVAL;
                // A healthy stream can stay on the old output after a missed notification.
                if default_id(enumerator, AudioFlow::Render, eConsole)?.as_deref()
                    != Some(self.endpoint_id.as_str())
                {
                    break;
                }
            }
            let mut drained = self.drain(&mut analyzer, control)?;
            let now = Instant::now();
            if analyzer.needs_tick() && (!drained.received_packet || analyzer.is_sleeping()) {
                // Fill a gap when playback stops or complete an audible partial hop
                // from an idle probe without charging it for the entire probe wait.
                let elapsed = if drained.received_packet {
                    FRAME_INTERVAL
                } else {
                    (now - last_poll).min(Duration::from_secs(1))
                };
                let silent_frames =
                    (elapsed.as_secs_f64() * f64::from(self.format.sample_rate)).round() as usize;
                drained.analyzed_frame |= analyzer.push_silence(silent_frames);
            }
            last_poll = now;
            if !control.interrupted() {
                output.update(&analyzer, drained.analyzed_frame, now);
            }
        }
        Ok(())
    }
}

impl Drop for AudioStream {
    fn drop(&mut self) {
        let _ = unsafe { self.client.Stop() };
    }
}

struct Output<F> {
    callback: F,
    active: bool,
    idle_sent: bool,
    pending_frame: bool,
    last_frame: Option<Instant>,
}

impl<F: FnMut(LumiEvent)> Output<F> {
    fn new(callback: F) -> Self {
        Self {
            callback,
            active: false,
            idle_sent: false,
            pending_frame: false,
            last_frame: None,
        }
    }

    fn idle(&mut self) {
        self.active = false;
        self.pending_frame = false;
        if !self.idle_sent {
            self.idle_sent = true;
            (self.callback)(LumiEvent::SpectrumIdle);
        }
    }

    fn update(&mut self, analyzer: &SpectrumAnalyzer, analyzed_frame: bool, now: Instant) {
        if analyzer.is_sleeping() {
            self.idle();
            return;
        }
        self.pending_frame |= analyzed_frame;
        if self.pending_frame
            && self
                .last_frame
                .is_none_or(|last| now - last >= FRAME_INTERVAL)
        {
            self.pending_frame = false;
            if self.active || analyzer.bars().iter().any(|&level| level != 0.0) {
                self.active = true;
                self.idle_sent = false;
                self.last_frame = Some(now);
                (self.callback)(LumiEvent::SpectrumReady(*analyzer.bars()));
            }
        }
    }
}

fn capture_loop(control: &Control, output: &mut Output<impl FnMut(LumiEvent)>) -> Result<()> {
    let _com = ComApartment::initialize()?;
    let mut last_error = None;
    let mut last_fast_retry: Option<Instant> = None;
    while !control.stop.load(Ordering::Acquire) {
        control.reconnect.swap(false, Ordering::AcqRel);
        let result = (|| {
            let enumerator: IMMDeviceEnumerator =
                unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)? };
            AudioStream::open(&enumerator)?.run(&enumerator, control, output)
        })();
        if control.interrupted() {
            last_fast_retry = None;
            continue;
        }
        let Err(error) = result else {
            output.idle();
            last_error = None;
            last_fast_retry = None;
            continue;
        };
        let code = error.code();
        let now = Instant::now();
        if code == AUDCLNT_E_DEVICE_INVALIDATED
            && last_fast_retry
                .is_none_or(|last| now - last >= Duration::from_millis(u64::from(RETRY_MS)))
        {
            // Reopen immediately after the first invalidation. Back off if a
            // replacement also fails so a disappearing device cannot spin.
            last_fast_retry = Some(now);
            continue;
        }
        if last_error != Some(code) {
            eprintln!("WASAPI loopback is waiting for a render endpoint: {error}");
            last_error = Some(code);
        }
        output.idle();
        if unsafe { WaitForSingleObject(control.wake.handle(), RETRY_MS) } == WAIT_FAILED {
            return Err(Error::from_win32());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    #[test]
    fn downmixes_float_and_pcm16_stereo_frames() {
        let floats: Vec<_> = [0.25f32, 0.75, -0.25, -0.75]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect();
        let pcm: Vec<_> = [4096i16, 12288, -4096, -12288]
            .into_iter()
            .flat_map(i16::to_le_bytes)
            .collect();
        let format = Format {
            encoding: Encoding::Float,
            channels: 2,
            sample_rate: 48_000,
        };
        assert!(format.frames(&floats).eq([0.5, -0.5]));
        let format = Format {
            encoding: Encoding::Pcm16,
            ..format
        };
        assert!(format.frames(&pcm).eq([0.25, -0.25]));
    }

    #[test]
    fn idle_packets_skip_analysis_and_do_not_emit_another_idle() {
        let events = RefCell::new(Vec::new());
        let mut output = Output::new(|event| events.borrow_mut().push(event));
        let mut analyzer = SpectrumAnalyzer::default();
        analyzer.push_silence(48_000);
        let now = Instant::now();
        output.update(&analyzer, true, now);
        let format = Format {
            encoding: Encoding::Float,
            channels: 1,
            sample_rate: 48_000,
        };
        let low = 0.0005_f32.to_le_bytes().repeat(800);
        let silent = unsafe {
            format.analyze_packet(
                &mut analyzer,
                ptr::null(),
                800,
                AUDCLNT_BUFFERFLAGS_SILENT.0 as u32,
            )
        }
        .unwrap();
        let quiet = unsafe { format.analyze_packet(&mut analyzer, low.as_ptr(), 800, 0) }.unwrap();
        assert!(!silent && !quiet && !analyzer.needs_tick());
        output.update(&analyzer, silent || quiet, now + Duration::from_millis(200));
        assert!(matches!(&events.borrow()[..], [LumiEvent::SpectrumIdle]));
    }

    #[test]
    fn spectrum_frames_are_throttled_but_idle_is_immediate() {
        let events = RefCell::new(Vec::new());
        let mut output = Output::new(|event| events.borrow_mut().push(event));
        let mut analyzer = SpectrumAnalyzer::default();
        analyzer.push_iter((0..3_200).map(|i| 0.5 * (i as f32 * 0.06).sin()));
        let now = Instant::now();
        output.update(&analyzer, true, now);
        output.update(&analyzer, true, now + Duration::from_millis(2));
        assert_eq!(events.borrow().len(), 1);
        output.update(&analyzer, false, now + FRAME_INTERVAL);
        assert_eq!(events.borrow().len(), 2);
        analyzer.push_silence(48_000);
        output.update(
            &analyzer,
            true,
            now + FRAME_INTERVAL + Duration::from_millis(1),
        );
        assert!(matches!(
            events.borrow().last(),
            Some(LumiEvent::SpectrumIdle)
        ));
    }

    #[test]
    fn sends_one_idle_event_per_silent_interval() {
        let events = RefCell::new(Vec::new());
        let mut output = Output::new(|event| events.borrow_mut().push(event));
        let mut analyzer = SpectrumAnalyzer::default();
        analyzer.push_silence(48_000);
        let now = Instant::now();
        output.update(&analyzer, true, now);
        output.update(&analyzer, false, now);
        analyzer.push_iter((0..3_200).map(|i| 0.5 * (i as f32 * 0.06).sin()));
        output.update(&analyzer, true, now);
        analyzer.push_silence(48_000);
        output.update(&analyzer, true, now);
        assert!(matches!(
            &events.borrow()[..],
            [
                LumiEvent::SpectrumIdle,
                LumiEvent::SpectrumReady(_),
                LumiEvent::SpectrumIdle,
            ]
        ));
    }
}
