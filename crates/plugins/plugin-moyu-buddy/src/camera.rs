//! 本地摄像头低分采集模块（基于 nokhwa Windows MSMF，支持暂停释放与冲突重连）。

use nokhwa::{
    Camera,
    pixel_format::RgbFormat,
    utils::{CameraIndex, RequestedFormat, RequestedFormatType, Resolution},
};
use windows::Win32::{
    Media::MediaFoundation::{MF_API_VERSION, MFSTARTUP_NOSOCKET, MFShutdown, MFStartup},
    System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    },
};

pub struct CapturedFrame {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

/// 持有当前采集线程上的 COM STA 与 Media Foundation 额外引用计数。
///
/// `nokhwa-bindings-windows` 在 `MediaFoundationDevice::drop` 中会先调用 `MFShutdown()` 与
/// `CoUninitialize()`，然后 Rust 才释放结构体的 `IMFSourceReader` 字段；若计数降为 0，
/// 会导致暂停释放摄像头后无法重新唤醒（或被 Core Audio 切到 MTA 后永久报 `RPC_E_CHANGED_MODE`）。
/// 由本守卫保持引用计数 >= 1，确保 `Camera` 释放时 COM/MF 仍存活，仅在 `CameraCapture` 销毁后收尾。
struct MfSessionGuard {
    com_owned: bool,
    mf_owned: bool,
}

impl MfSessionGuard {
    fn acquire() -> Self {
        let com_owned = unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok()
        };
        let mf_owned = unsafe { MFStartup(MF_API_VERSION, MFSTARTUP_NOSOCKET).is_ok() };
        Self {
            com_owned,
            mf_owned,
        }
    }
}

impl Drop for MfSessionGuard {
    fn drop(&mut self) {
        if self.mf_owned {
            let _ = unsafe { MFShutdown() };
        }
        if self.com_owned {
            unsafe { CoUninitialize() };
        }
    }
}

pub struct CameraCapture {
    index: u32,
    camera: Option<Camera>,
    pub last_error: Option<String>,
    // 声明在 `camera` 之后，保证按字段逆序析构时先释放 `camera` 再释放 COM/MF。
    _mf_guard: MfSessionGuard,
}

impl CameraCapture {
    pub fn new(index: u32) -> Self {
        Self {
            index,
            camera: None,
            last_error: None,
            _mf_guard: MfSessionGuard::acquire(),
        }
    }

    pub fn set_index(&mut self, index: u32) {
        if self.index != index {
            self.release();
            self.index = index;
        }
    }

    pub fn release(&mut self) {
        if let Some(mut cam) = self.camera.take() {
            let _ = cam.stop_stream();
        }
    }

    pub fn is_open(&self) -> bool {
        self.camera.is_some()
    }

    fn ensure_open(&mut self) -> Result<(), String> {
        if self.camera.is_some() {
            return Ok(());
        }
        let idx = CameraIndex::Index(self.index);
        let requested = RequestedFormat::new::<RgbFormat>(RequestedFormatType::Closest(
            nokhwa::utils::CameraFormat::new(
                Resolution::new(640, 360),
                nokhwa::utils::FrameFormat::MJPEG,
                15,
            ),
        ));
        let mut cam = match Camera::new(idx.clone(), requested) {
            Ok(c) => c,
            Err(_) => {
                // 若设备不支持 MJPEG 640×360，回退到任意兼容低分格式
                let fallback = RequestedFormat::new::<RgbFormat>(
                    RequestedFormatType::AbsoluteHighestFrameRate,
                );
                Camera::new(idx, fallback).map_err(|e| format!("打开摄像头失败: {e}"))?
            }
        };
        cam.open_stream()
            .map_err(|e| format!("启动摄像头流失败（可能被会议软件占用）: {e}"))?;
        self.camera = Some(cam);
        self.last_error = None;
        Ok(())
    }

    pub fn read_frame(&mut self) -> Result<CapturedFrame, String> {
        if let Err(err) = self.ensure_open() {
            self.last_error = Some(err.clone());
            return Err(err);
        }
        let Some(cam) = self.camera.as_mut() else {
            return Err("摄像头未打开".into());
        };
        let buf = match cam.frame() {
            Ok(frame) => frame,
            Err(err) => {
                self.release();
                let msg = format!("读取画面失败（可能被占用）: {err}");
                self.last_error = Some(msg.clone());
                return Err(msg);
            }
        };
        let decoded = buf
            .decode_image::<RgbFormat>()
            .map_err(|e| format!("解码摄像头帧失败: {e}"))?;
        let width = decoded.width();
        let height = decoded.height();
        self.last_error = None;
        Ok(CapturedFrame {
            width,
            height,
            rgb: decoded.into_raw(),
        })
    }
}

impl Drop for CameraCapture {
    fn drop(&mut self) {
        self.release();
    }
}
