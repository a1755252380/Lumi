//! 独立屏幕的壁纸缓存。工作线程负责 COM、文件元数据、解码和模糊，绘制只读不可变快照。
use super::*;
use std::{cell::RefCell, collections::HashMap, marker::PhantomData, rc::Rc};
use windows::Win32::{
    Foundation::RECT,
    System::Com::*,
    UI::Shell::{DesktopWallpaper, IDesktopWallpaper},
};

type Key = [i32; 5];
#[derive(Default)]
struct Entry {
    check: Option<Instant>,
    loading: bool,
    key: Option<WallpaperKey>,
    image: Option<Arc<BakedWallpaper>>,
}
static CACHE: OnceLock<Mutex<HashMap<Key, Entry>>> = OnceLock::new();
thread_local! {
    // 外层 None 代表非组件调用，内层 None 代表本屏仍在准备，不能误用其他屏的壁纸。
    static ACTIVE:RefCell<Option<Option<Arc<BakedWallpaper>>>>=const{RefCell::new(None)};
}
pub(super) fn active() -> Option<Option<Arc<BakedWallpaper>>> {
    ACTIVE.with(|v| v.borrow().clone())
}

/// 仅在当前渲染线程生效，离开作用域后恢复上一层壁纸。
#[must_use]
pub struct MonitorScope(Option<Option<Arc<BakedWallpaper>>>, PhantomData<Rc<()>>);
impl Drop for MonitorScope {
    fn drop(&mut self) {
        ACTIVE.with(|v| v.replace(self.0.take()));
    }
}

#[cfg(test)]
pub(super) fn test_scope(image:Arc<BakedWallpaper>)->MonitorScope {
    MonitorScope(ACTIVE.with(|v| v.replace(Some(Some(image)))), PhantomData)
}

fn cache() -> &'static Mutex<HashMap<Key, Entry>> {
    CACHE.get_or_init(Default::default)
}
fn key(r: RECT, dpi: u32) -> Key {
    [r.left, r.top, r.right, r.bottom, dpi as i32]
}

/// 按屏幕完整物理矩形定位 Windows 壁纸。相同分辨率的不同屏幕不能共用采样结果。
pub fn monitor_scope(r: RECT, dpi: u32) -> MonitorScope {
    let image = cache()
        .lock()
        .ok()
        .and_then(|c| c.get(&key(r, dpi)).and_then(|e| e.image.clone()));
    MonitorScope(ACTIVE.with(|v| v.replace(Some(image))), PhantomData)
}

/// 由已有显示器轮询驱动。返回当前版本，发生变化时需重绘包含静态组件的画布。
pub fn monitor_generation(r: RECT, dpi: u32) -> u64 {
    let id = key(r, dpi);
    let Ok(mut c) = cache().lock() else { return 0 };
    c.retain(|_, v| {
        v.loading
            || v.check
                .is_none_or(|t| t.elapsed() < Duration::from_secs(15))
    });
    let entry = c.entry(id).or_default();
    let generation = entry.image.as_ref().map_or(0, |b| b.generation);
    if entry.loading
        || entry
            .check
            .is_some_and(|t| t.elapsed() < Duration::from_secs(5))
    {
        return generation;
    }
    entry.loading = true;
    entry.check = Some(Instant::now());
    let previous = entry.key.clone();
    drop(c);
    let result = std::thread::Builder::new()
        .name("lumi-screen-wallpaper".into())
        .spawn(move || {
            let path = path_for(r).unwrap_or_else(query_wallpaper_path);
            let size = [(r.right - r.left) as f32, (r.bottom - r.top) as f32]
                .map(|v| v * 96. / dpi.max(1) as f32);
            let key = wallpaper_key(path, size);
            let changed = previous.as_ref() != Some(&key);
            let baked = changed.then(|| bake(&key, size)).flatten();
            if let Ok(mut c) = cache().lock()
                && let Some(e) = c.get_mut(&id)
            {
                e.loading = false;
                if changed {
                    e.key = baked.as_ref().map(|_| key);
                    e.image = baked;
                }
            }
        });
    if result.is_err()
        && let Ok(mut c) = cache().lock()
        && let Some(e) = c.get_mut(&id)
    {
        e.loading = false;
    }
    generation
}

fn path_for(rect: RECT) -> Option<String> {
    // SAFETY: 独立工作线程配对初始化和释放 COM，所有系统分配字符串在当前线程释放。
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
        let result = (|| {
            let desktop: IDesktopWallpaper =
                CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL).ok()?;
            for i in 0..desktop.GetMonitorDevicePathCount().ok()? {
                let Ok(id) = desktop.GetMonitorDevicePathAt(i) else {
                    continue;
                };
                if id.is_null() {
                    continue;
                }
                let matches = desktop.GetMonitorRECT(id).ok() == Some(rect);
                let path = matches.then(|| desktop.GetWallpaper(id).ok()).flatten();
                CoTaskMemFree(Some(id.0.cast()));
                if let Some(path) = path
                    && !path.is_null()
                {
                    let value = path.to_string().ok();
                    CoTaskMemFree(Some(path.0.cast()));
                    return value;
                }
            }
            None
        })();
        CoUninitialize();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wallpaper_scope_separates_equal_size_monitors_and_restores_outer_frame() {
        let a = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };
        let b = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let view = WallpaperViewport {
            monitor_size: [1920., 1080.],
            card_origin: [48., 48.],
            card_scale: 1.,
        };
        for (rect, tone, generation) in [(a, 0, 101), (b, 255, 102)] {
            let image = BakedWallpaper {
                generation,
                width: 4,
                height: 4,
                variants: [vec![tone; 64], vec![], vec![], vec![], vec![], vec![], vec![]],
            };
            cache().lock().unwrap().insert(
                key(rect, 96),
                Entry {
                    check: Some(Instant::now()),
                    image: Some(Arc::new(image)),
                    ..Default::default()
                },
            );
        }
        let mut cfg = lumi_core::config::DesktopWidgets {
            theme_mode: "wallpaper".into(),
            ..Default::default()
        };
        {
            let _a = monitor_scope(a, 96);
            assert_eq!(contrast_generation(view.monitor_size), 101);
            assert!(!crate::widgets::widget_light(&cfg, 0, true, Some(view)));
            {
                let _b = monitor_scope(b, 96);
                assert_eq!(contrast_generation(view.monitor_size), 102);
                assert!(crate::widgets::widget_light(&cfg, 0, false, Some(view)));
                cfg.card_mut(0).theme_mode = Some("dark".into());
                assert!(!crate::widgets::widget_light(&cfg, 0, true, Some(view)));
            }
            cfg.card_mut(0).theme_mode = None;
            assert!(!crate::widgets::widget_light(&cfg, 0, true, Some(view)));
        }
        assert!(active().is_none());
        let mut entries = cache().lock().unwrap();
        entries.remove(&key(a, 96));
        entries.remove(&key(b, 96));
    }
}
