//! 仅调试版按需采样。只记录进程与队列计数，不记录事件内容。
use super::EventSink;
use std::{sync::mpsc, time::Duration};
use windows::Win32::System::{
    ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX},
    Threading::{
        GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetGuiResources, GetProcessHandleCount,
    },
};

fn snapshot() -> windows::core::Result<(usize, usize, u32, u32, u32)> {
    let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
    let mut handles = 0;
    // SAFETY: 当前进程伪句柄无需关闭。扩展结构以基础结构为前缀，传入实际分配长度。
    unsafe {
        let process = GetCurrentProcess();
        let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        GetProcessMemoryInfo(process, std::ptr::addr_of_mut!(counters).cast(), size)?;
        GetProcessHandleCount(process, &mut handles)?;
        Ok((
            counters.PrivateUsage,
            counters.WorkingSetSize,
            handles,
            GetGuiResources(process, GR_GDIOBJECTS),
            GetGuiResources(process, GR_USEROBJECTS),
        ))
    }
}

// 返回端随宿主销毁自动断开，采样线程立即被唤醒退出。
pub(crate) fn start(events: &EventSink) -> Option<mpsc::Sender<()>> {
    if std::env::var_os("LUMI_RESOURCE_STATS").as_deref() != Some(std::ffi::OsStr::new("1")) {
        return None;
    }
    let queue = std::sync::Arc::downgrade(&events.queue);
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("lumi-resource-stats".into())
        .spawn(move || {
            while let Some((depth, merged, dropped)) = queue.upgrade().map(|q| q.stats()) {
                if let Ok((private, ws, handles, gdi, user)) = snapshot() {
                    let detail = format!(
                        "private_bytes={private} working_set={ws} handles={handles} gdi={gdi} user={user} queued={depth} merged={merged} dropped={dropped}"
                    );
                    lumi_core::diag_log::log_event("resources", &detail);
                }
                if !matches!(rx.recv_timeout(Duration::from_secs(10)), Err(mpsc::RecvTimeoutError::Timeout)) {
                    break;
                }
            }
        })
        .ok()?;
    Some(tx)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sampling_reads_live_process() {
        let (private, ws, handles, _, _) = snapshot().unwrap();
        assert!(private > 0 && ws > 0 && handles > 0);
    }

    #[test]
    #[ignore = "Windows CoreAudio 重载对照测试"]
    fn resource_controls() {
        use lumi_core::event::LumiEvent;
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
        let phase = |name: &str, action: &dyn Fn()| {
            for _ in 0..50 {
                action();
            }
            let before = snapshot().unwrap();
            for _ in 0..1000 {
                action();
            }
            let after = snapshot().unwrap();
            eprintln!("{name} 1000 rounds before={before:?} after={after:?}");
        };
        phase("queue", &|| {
            let sink = EventSink::new(0);
            for n in 0..1000 {
                sink.send(LumiEvent::IslandFileDragHover(n % 2 == 0));
            }
        });
        let subscribe = || {
            let sink = EventSink::new(0);
            let weak = std::sync::Arc::downgrade(&sink.queue);
            drop(
                lumi_audio::AudioNotifier::new(
                    &Default::default(),
                    Box::new(move |e| sink.send(e)),
                )
                .unwrap(),
            );
            assert!(weak.upgrade().is_none());
        };
        // 每次成功初始化均配对释放，比较宿主长期持有 COM 与独立重建两种情况。
        phase("COM only", &|| unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
            CoUninitialize();
        });
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
        }
        phase("shared COM", &subscribe);
        unsafe {
            CoUninitialize();
        }
        phase("fresh COM", &subscribe);
    }

    #[test]
    #[ignore = "Windows 本机资源压力测试，复用宿主通知注册并模拟延迟消费"]
    fn resource_soak() {
        use lumi_audio::AudioNotifier;
        use lumi_core::event::LumiEvent;
        let duration = std::env::var("LUMI_SOAK_SECONDS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(60u64)
            .clamp(1, 86400);
        let start = std::time::Instant::now();
        let mut rounds = 0;
        let mut next_sample = 0;
        let mut initial = None;
        let sink = EventSink::new(0);
        let producer = sink.clone();
        let audio =
            AudioNotifier::new(&Default::default(), Box::new(move |e| producer.send(e))).unwrap();
        while start.elapsed().as_secs() < duration {
            for n in 0..10000 {
                sink.send(LumiEvent::IslandFileDragHover(n % 2 == 0));
            }
            assert!(sink.queue.stats().0 <= 256);
            assert_eq!(sink.queue.stats().2, 0);
            while !sink.queue.take().is_empty() {}
            rounds += 1;
            if start.elapsed().as_secs() >= next_sample {
                let sample = snapshot().unwrap();
                eprintln!(
                    "elapsed={:?} rounds={rounds} (private,ws,handles,gdi,user)={sample:?}",
                    start.elapsed()
                );
                initial.get_or_insert(sample);
                next_sample += 10;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        drop(audio);
        assert_eq!(std::sync::Arc::strong_count(&sink.queue), 1);
        let final_sample = snapshot().unwrap();
        eprintln!("rounds={rounds} final={final_sample:?}");
        let initial = initial.unwrap();
        assert!(
            final_sample.2 <= initial.2 + 20
                && final_sample.3 <= initial.3 + 2
                && final_sample.4 <= initial.4 + 2
        );
    }
}
