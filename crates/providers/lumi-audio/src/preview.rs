//! 主程序与设置中心的本机会话预览。只传 64 个归一化频段和状态，不传 PCM。
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use windows::{
    Win32::{
        Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
        System::Memory::*,
    },
    core::HSTRING,
};
pub const WAITING: u32 = 1;
pub const FAILED: u32 = 2;
pub const IDLE: u32 = 3;
pub const LIVE: u32 = 4;
const WORDS: usize = 67;
const SIZE: usize = WORDS * 4;
type Frame = [AtomicU32; WORDS];

pub struct Preview {
    handle: windows::Win32::Foundation::HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    writer: bool,
}

fn stamp() -> u32 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u32
}

impl Preview {
    /// PID 区分宿主，版本号隔离不同布局，设置进程仅请求读权限。
    pub fn open(pid: u32, source: &str, writer: bool) -> Option<Self> {
        let name = HSTRING::from(format!("Local\\Lumi.Spectrum.v1.{pid}.{source}"));
        // SAFETY: 固定长度、页对齐的共享区。保持命名句柄直到视图销毁，允许设置进程后续打开。
        unsafe {
            let handle = if writer {
                CreateFileMappingW(
                    INVALID_HANDLE_VALUE,
                    None,
                    PAGE_READWRITE,
                    0,
                    SIZE as u32,
                    &name,
                )
            } else {
                OpenFileMappingW(FILE_MAP_READ.0, false, &name)
            }
            .ok()?;
            let view = MapViewOfFile(
                handle,
                if writer {
                    FILE_MAP_WRITE
                } else {
                    FILE_MAP_READ
                },
                0,
                0,
                SIZE,
            );
            if view.Value.is_null() {
                let _ = CloseHandle(handle);
                return None;
            }
            Some(Self {
                handle,
                view,
                writer,
            })
        }
    }

    fn words(&self) -> &Frame {
        // SAFETY: 视图覆盖整个 Frame，所有跨进程访问均为原子操作。
        unsafe { &*self.view.Value.cast::<Frame>() }
    }

    pub(crate) fn publish(&self, status: u32, bars: &[f32; 64]) {
        if !self.writer {
            return;
        }
        let data = self.words();
        let seq = data[0].load(SeqCst) | 1;
        data[0].store(seq, SeqCst);
        data[1].store(stamp(), SeqCst);
        data[2].store(status, SeqCst);
        for (cell, value) in data[3..].iter().zip(bars) {
            cell.store(value.to_bits(), SeqCst);
        }
        data[0].store(seq.wrapping_add(1), SeqCst);
    }

    /// 不阻塞 UI。拒绝过期或撕裂的帧，并校验来自其他进程的数值。
    pub fn read(&self) -> Option<(u32, [f32; 64])> {
        let data = self.words();
        for _ in 0..3 {
            let seq = data[0].load(SeqCst);
            if seq & 1 != 0 {
                continue;
            }
            let time = data[1].load(SeqCst);
            let state = data[2].load(SeqCst);
            let bars = std::array::from_fn(|i| f32::from_bits(data[i + 3].load(SeqCst)));
            if seq == data[0].load(SeqCst)
                && stamp().wrapping_sub(time) < 2500
                && bars.iter().all(|x| (0.0..=1.0).contains(x))
            {
                return Some((state, bars));
            }
        }
        None
    }
}
impl Drop for Preview {
    fn drop(&mut self) {
        // SAFETY: 当前对象独占该视图的释放权。
        unsafe {
            let _ = UnmapViewOfFile(self.view);
            let _ = CloseHandle(self.handle);
        }
    }
}
#[test]
fn preview_across_processes() {
    const KEY: &str = "LUMI_SPECTRUM_TEST_PID";
    if let Ok(pid) = std::env::var(KEY) {
        let reader = Preview::open(pid.parse().unwrap(), "fixture", false).unwrap();
        assert_eq!(reader.read(), Some((LIVE, [0.75; 64])));
        return;
    }
    let pid = std::process::id();
    let writer = Preview::open(pid, "fixture", true).unwrap();
    writer.publish(LIVE, &[0.75; 64]);
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "preview::preview_across_processes"])
        .env(KEY, pid.to_string())
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stdout)
    );
}

#[test]
fn preview_round_trip() {
    let writer = Preview::open(std::process::id(), "system", true).unwrap();
    let reader = Preview::open(std::process::id(), "system", false).unwrap();
    assert!(Preview::open(std::process::id(), "other.exe", false).is_none());
    writer.publish(LIVE, &[0.42; 64]);
    assert_eq!(reader.read(), Some((LIVE, [0.42; 64])));
    writer.publish(LIVE, &[f32::NAN; 64]);
    assert!(reader.read().is_none());
}
