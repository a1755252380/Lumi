//! 只读取系统共享视频流，不修改驱动格式，不打开音频或红外流。
use windows::{
    Foundation::TypedEventHandler,
    Graphics::Imaging::{BitmapSize, SoftwareBitmap},
    Media::{
        Capture::{
            Frames::{MediaFrameReaderStartStatus, MediaFrameSourceKind},
            MediaCapture, MediaCaptureFailedEventHandler, MediaCaptureInitializationSettings,
            MediaCaptureMemoryPreference, MediaCaptureSharingMode, MediaStreamType,
            StreamingCaptureMode,
        },
        MediaProperties::MediaEncodingSubtypes,
    },
    Storage::Streams::{Buffer, DataReader},
    Win32::{
        Foundation::E_FAIL,
        Media::MediaFoundation::*,
        System::{
            Com::CoTaskMemFree,
            WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
        },
    },
    core::{Error, HSTRING, PWSTR, Result as WinResult},
};
pub struct CapturedFrame {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

struct Runtime;
impl Drop for Runtime {
    fn drop(&mut self) {
        // SAFETY: 采集线程完成两项初始化后才构造，所有读帧对象先释放。
        unsafe {
            let _ = MFShutdown();
            RoUninitialize();
        }
    }
}
fn runtime() -> WinResult<Runtime> {
    // SAFETY: 独立的 MTA 采集线程，不改变 UI 或音频线程的 COM 模式。
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED)?;
        if let Err(err) = MFStartup(MF_API_VERSION, MFSTARTUP_NOSOCKET) {
            RoUninitialize();
            return Err(err);
        }
    }
    Ok(Runtime)
}
/// 沿用原 MSMF 枚举顺序和设备索引，仅查询符号链接，不激活独占源。
fn device_id(index: u32) -> WinResult<HSTRING> {
    // SAFETY: 枚举数组及字符串均由 MF 分配。先释放每个接口，再释放数组。
    unsafe {
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 1)?;
        let attrs = attrs.ok_or_else(|| Error::from(E_FAIL))?;
        attrs.SetGUID(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        )?;
        let mut raw = std::ptr::null_mut();
        let mut count = 0;
        MFEnumDeviceSources(&attrs, &mut raw, &mut count)?;
        if raw.is_null() {
            return Err(Error::from(E_FAIL));
        }
        let items = std::slice::from_raw_parts_mut(raw, count as usize);
        let device = items.get_mut(index as usize).and_then(Option::take);
        for item in items {
            *item = None;
        }
        CoTaskMemFree(Some(raw.cast()));
        let mut ptr = PWSTR::null();
        let mut len = 0;
        device
            .ok_or_else(|| Error::from(E_FAIL))?
            .GetAllocatedString(
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
                &mut ptr,
                &mut len,
            )?;
        if ptr.is_null() {
            return Err(Error::from(E_FAIL));
        }
        let id = HSTRING::from_wide(std::slice::from_raw_parts(ptr.0, len as usize));
        CoTaskMemFree(Some(ptr.0.cast()));
        id
    }
}
fn rgb(bitmap: &SoftwareBitmap) -> WinResult<CapturedFrame> {
    let width = bitmap.PixelWidth()? as u32;
    let height = bitmap.PixelHeight()? as u32;
    let bytes = width
        .checked_mul(height)
        .and_then(|n| n.checked_mul(4))
        .filter(|n| *n > 0 && *n <= 4096 * 4096 * 4)
        .ok_or_else(|| Error::from(E_FAIL))?;
    let buffer = Buffer::Create(bytes)?;
    bitmap.CopyToBuffer(&buffer)?;
    let mut data = vec![0; bytes as usize];
    DataReader::FromBuffer(&buffer)?.ReadBytes(&mut data)?;
    let mut rgb = Vec::with_capacity(bytes as usize / 4 * 3);
    for &[b, g, r, _] in data.as_chunks::<4>().0 {
        rgb.extend_from_slice(&[r, g, b]);
    }
    Ok(CapturedFrame { width, height, rgb })
}
/// 绝不回退到独占采集，即使当前驱动不支持共享。
fn shared_settings(id: &HSTRING) -> WinResult<MediaCaptureInitializationSettings> {
    let settings = MediaCaptureInitializationSettings::new()?;
    settings.SetVideoDeviceId(id)?;
    settings.SetStreamingCaptureMode(StreamingCaptureMode::Video)?;
    settings.SetMemoryPreference(MediaCaptureMemoryPreference::Cpu)?;
    settings.SetSharingMode(MediaCaptureSharingMode::SharedReadOnly)?;
    Ok(settings)
}

fn capture(
    index: u32,
    hd: bool,
    stop: &AtomicBool,
    tx: &mpsc::SyncSender<CapturedFrame>,
    requested: &AtomicBool,
) -> WinResult<()> {
    let _rt = runtime()?;
    let settings = shared_settings(&device_id(index)?)?;
    if stop.load(Ordering::Acquire) || !crate::priority::interactive() {
        return Ok(());
    }
    let camera = MediaCapture::new()?;
    // 系统切换采集设备、撤销共享或驱动中断时直接退出，不等待四秒无帧超时。
    let failed = Arc::new(AtomicBool::new(false));
    let notify = failed.clone();
    let failure_token = camera.Failed(&MediaCaptureFailedEventHandler::new(move |_, _| {
        notify.store(true, Ordering::Release);
        Ok(())
    }))?;
    let result = (|| {
        camera.InitializeWithSettingsAsync(&settings)?.get()?;
        if stop.load(Ordering::Acquire) || !crate::priority::interactive() {
            return Ok(());
        }
        let mut source = None;
        for entry in camera.FrameSources()? {
            let src = entry.Value()?;
            let info = src.Info()?;
            if info.SourceKind()? != MediaFrameSourceKind::Color {
                continue;
            }
            match info.MediaStreamType()? {
                MediaStreamType::VideoPreview => {
                    source = Some(src);
                    break;
                }
                MediaStreamType::VideoRecord => source = Some(src),
                _ => {}
            }
        }
        let source = source.ok_or_else(|| Error::from(E_FAIL))?;
        let format = source.CurrentFormat()?.VideoFormat()?;
        let (w, h) = (format.Width()?, format.Height()?);
        let limit = if hd { 1280. } else { 640. };
        let ratio = (limit / w.max(h).max(1) as f64).min(1.);
        // 仅缩放本插件的输出副本。共享模式不可设置源分辨率、曝光或帧率。
        let size = BitmapSize {
            Width: ((w as f64 * ratio) as u32).max(2) & !1,
            Height: ((h as f64 * ratio) as u32).max(2) & !1,
        };
        let reader = camera
            .CreateFrameReaderWithSubtypeAndSizeAsync(
                &source,
                &MediaEncodingSubtypes::Bgra8()?,
                size,
            )?
            .get()?;
        let (arrived, queue) = mpsc::sync_channel(1);
        let token = reader.FrameArrived(&TypedEventHandler::new(move |_, _| {
            let _ = arrived.try_send(());
            Ok(())
        }))?;
        let result = (|| {
            if stop.load(Ordering::Acquire) || !crate::priority::interactive() {
                return Ok(());
            }
            if reader.StartAsync()?.get()? != MediaFrameReaderStartStatus::Success {
                return Err(Error::from(E_FAIL));
            }
            let mut next_check = Instant::now();
            while !stop.load(Ordering::Acquire) && !failed.load(Ordering::Acquire) {
                // 模型推理或窗口动作耗时较长时，采集线程仍可独立释放锁屏设备。
                if Instant::now() >= next_check {
                    if !crate::priority::interactive() {
                        break;
                    }
                    next_check = Instant::now() + Duration::from_millis(100);
                }
                if queue.recv_timeout(Duration::from_millis(25)).is_err() {
                    continue;
                }
                // 只有守护线程需要新画面时才复制最新帧，既不积压旧帧也不满帧转换。
                if !requested.load(Ordering::Acquire) {
                    continue;
                }
                let Ok(frame) = reader.TryAcquireLatestFrame() else {
                    continue;
                };
                let bitmap = frame.VideoMediaFrame().and_then(|v| v.SoftwareBitmap());
                let _ = frame.Close();
                let bitmap = bitmap?;
                let output = rgb(&bitmap);
                let _ = bitmap.Close();
                requested.store(false, Ordering::Release);
                if tx.try_send(output?).is_err() {
                    break;
                }
            }
            Ok(())
        })();
        let _ = reader.RemoveFrameArrived(token);
        let _ = reader.Close();
        result
    })();
    let _ = camera.RemoveFailed(failure_token);
    let _ = camera.Close();
    result
}

struct Stream {
    stop: Arc<AtomicBool>,
    handle: thread::JoinHandle<()>,
    ready: mpsc::Receiver<CapturedFrame>,
    requested: Arc<AtomicBool>,
    waiting: bool,
    last_received: Instant,
}
impl Stream {
    fn start(index: u32, hd: bool) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let done = stop.clone();
        let requested = Arc::new(AtomicBool::new(false));
        let demand = requested.clone();
        let (tx, ready) = mpsc::sync_channel(1);
        let handle = thread::Builder::new()
            .name("moyu-shared-camera".into())
            .spawn(move || {
                if let Err(e) = capture(index, hd, &done, &tx, &demand) {
                    eprintln!("共享摄像头暂不可用 {:?}", e.code());
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            stop,
            handle,
            ready,
            requested,
            waiting: false,
            last_received: Instant::now(),
        })
    }
}
pub struct CameraCapture {
    index: u32,
    stream: Option<Stream>,
    hd: bool,
    stopping: Option<thread::JoinHandle<()>>,
}
impl CameraCapture {
    pub fn new(index: u32, hd: bool) -> Self {
        Self {
            index,
            stream: None,
            hd,
            stopping: None,
        }
    }
    pub fn is_open(&self) -> bool {
        self.stream.is_some()
    }
    pub fn release(&mut self) {
        if let Some(stream) = self.stream.take() {
            stream.stop.store(true, Ordering::Release);
            // 驱动可能卡在同步读帧，不能让停止操作阻塞老板键或退出还原。
            self.stopping = Some(stream.handle);
        }
    }
    pub fn configure(&mut self, index: u32, hd: bool) {
        self.release();
        self.index = index;
        self.hd = hd;
    }
    pub fn read_frame(&mut self) -> Result<Option<CapturedFrame>, String> {
        if self.stream.is_none() {
            if self.stopping.as_ref().is_some_and(|h| !h.is_finished()) {
                return Err("正在释放上一个摄像头".into());
            }
            if let Some(h) = self.stopping.take() {
                let _ = h.join();
            }
            self.stream = Some(Stream::start(self.index, self.hd)?);
        }
        let result = self.decode_latest();
        if result.is_err() {
            self.release();
        }
        result
    }
    fn decode_latest(&mut self) -> Result<Option<CapturedFrame>, String> {
        let stream = self.stream.as_mut().ok_or("摄像头未打开")?;
        // 采集阻塞时也要及时轮询老板键和暂停命令，连续超时才退避重连。
        if !stream.waiting {
            stream.requested.store(true, Ordering::Release);
            stream.waiting = true;
        }
        match stream.ready.recv_timeout(Duration::from_millis(30)) {
            Ok(f) => {
                stream.waiting = false;
                stream.last_received = Instant::now();
                Ok(Some(f))
            }
            Err(mpsc::RecvTimeoutError::Timeout)
                if stream.last_received.elapsed() < Duration::from_secs(4) =>
            {
                Ok(None)
            }
            Err(_) => Err("共享采集已退出或超时".into()),
        }
    }
}

impl Drop for CameraCapture {
    fn drop(&mut self) {
        self.release();
    }
}

#[test]
fn stalled_capture_can_be_stopped_without_waiting_for_driver() {
    let stop = Arc::new(AtomicBool::new(false));
    let signal = stop.clone();
    let (tx, ready) = mpsc::sync_channel(1);
    let handle = thread::spawn(move || {
        while !signal.load(Ordering::Acquire) {
            thread::sleep(Duration::from_millis(1));
        }
        drop(tx);
    });
    let mut camera = CameraCapture::new(0, true);
    camera.stream = Some(Stream {
        stop,
        handle,
        ready,
        requested: Arc::new(AtomicBool::new(false)),
        waiting: false,
        last_received: Instant::now(),
    });
    assert!(camera.read_frame().unwrap().is_none());
    camera.configure(1, false);
    assert!(!camera.is_open());
    camera.stopping.take().unwrap().join().unwrap();
}

#[test]
fn winrt_settings_and_frame_conversion_without_opening_camera() -> WinResult<()> {
    use windows::{Graphics::Imaging::BitmapPixelFormat, Storage::Streams::DataWriter};
    let _rt = runtime()?;
    let settings = shared_settings(&HSTRING::from("test-video"))?;
    assert_eq!(
        settings.SharingMode()?,
        MediaCaptureSharingMode::SharedReadOnly
    );
    assert_eq!(
        settings.StreamingCaptureMode()?,
        StreamingCaptureMode::Video
    );
    let writer = DataWriter::new()?;
    writer.WriteBytes(&[3, 2, 1, 255, 6, 5, 4, 255])?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &writer.DetachBuffer()?,
        BitmapPixelFormat::Bgra8,
        2,
        1,
    )?;
    let frame = rgb(&bitmap)?;
    bitmap.Close()?;
    assert_eq!(frame.rgb, [1, 2, 3, 4, 5, 6]);
    Ok(())
}
