use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs::{self, File},
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime},
};

use lumi_core::{config::AppConfig, event::ArtworkBitmap};
use lumi_render::canvas::Canvas;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, SIZE, WPARAM},
        Graphics::Direct2D::{Common::D2D_SIZE_U, ID2D1Bitmap1},
        Graphics::Gdi::{
            BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC,
            GetDIBits, GetObjectW, HBITMAP, ReleaseDC,
        },
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
        UI::{
            Shell::{
                IShellItemImageFactory, SHCreateItemFromParsingName, SHFILEINFOW, SHGFI_ICON,
                SHGSI_ICON, SHGetFileInfoW, SHGetStockIconInfo, SHSTOCKICONINFO, SHSTOCKICONID, SIID_APPLICATION, SIID_DESKTOPPC, SIID_RECYCLER,
                SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
            },
            WindowsAndMessaging::{
                DestroyIcon, GetIconInfo, HICON, ICONINFO, PostMessageW, PrivateExtractIconsW,
            },
        },
    },
    core::PCWSTR,
};

use crate::shell::{shortcut_identity, target_path, wide};

// 同一工作线程共享分辨率档位，限制高 DPI 下的缓存占用。
pub(crate) fn raster_edge(required: i32) -> usize {
    match required {
        ..=80 => 80,
        81..=128 => 128,
        129..=192 => 192,
        _ => 256,
    }
}

#[cfg(test)]
const EDGE: usize = 80;
#[cfg(test)]
const BYTES: usize = EDGE * EDGE * 4;
const MAX_IN_FLIGHT: usize = 64;
const DISK_CAPACITY: usize = 128;
const DISK_FORMAT: u8 = 4;
pub(crate) const RETRY_DELAY: Duration = Duration::from_secs(15);

#[derive(Default)]
struct IconEntry {
    image: Option<Arc<ArtworkBitmap>>,
    bitmap: Option<ID2D1Bitmap1>,
    dominant_rgb: Option<[u8; 3]>,
    retry_at: Option<Instant>,
}

impl IconEntry {
    fn loaded(value: Option<Arc<ArtworkBitmap>>, fallback: Option<Arc<ArtworkBitmap>>) -> Self {
        let dominant_rgb = value.as_ref().map(|image| {
            crate::icon_color::extract_dominant_rgb_bgra(&image.pixels, image.width, image.height)
        });
        Self {
            dominant_rgb,
            retry_at: value.is_none().then(|| Instant::now() + RETRY_DELAY),
            image: value.or(fallback),
            bitmap: None,
        }
    }
}

type IconResult = (
    String,
    Option<Arc<ArtworkBitmap>>,
    Option<Arc<ArtworkBitmap>>,
);

pub(crate) struct Icons {
    cache: HashMap<String, IconEntry>,
    generation: Option<u64>,
    pending: Vec<String>,
    waiting: VecDeque<String>,
    request: Option<SyncSender<String>>,
    result: Receiver<IconResult>,
    stopping: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Icons {
    pub fn start(host: HWND, message: u32, edge: usize) -> io::Result<Self> {
        let (request, work) = mpsc::sync_channel::<String>(MAX_IN_FLIGHT);
        let (send, result) = mpsc::channel();
        let stopping = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stopping);
        let host = host.0 as usize;
        let worker = thread::Builder::new()
            .name("lumi-dock-icons".into())
            .spawn(move || {
                let mut com: Option<bool> = None;
                let mut fallback = None;
                let directory = AppConfig::data_dir().join("cache").join("icons");
                while let Ok(target) = work.recv() {
                    if flag.load(Ordering::Acquire) {
                        break;
                    }
                    let icon = load(&directory, &target, &mut com, edge);
                    let placeholder = if icon.is_none() {
                        fallback
                            .get_or_insert_with(|| stock_icon(SIID_APPLICATION, edge).map(|pixels| bitmap(pixels, edge)).map(Arc::new))
                            .clone()
                    } else {
                        None
                    };
                    if send
                        .send((target, icon.map(Arc::new), placeholder))
                        .is_err()
                    {
                        break;
                    }
                    let _ = unsafe {
                        PostMessageW(HWND(host as *mut _), message, WPARAM(0), LPARAM(0))
                    };
                }
                if com == Some(true) {
                    unsafe { CoUninitialize() };
                }
            })?;
        Ok(Self {
            cache: HashMap::new(),
            generation: None,
            pending: Vec::new(),
            waiting: VecDeque::new(),
            request: Some(request),
            result,
            stopping,
            worker: Some(worker),
        })
    }

    /// 固定项跨 Dock 共享位图，只随固定项变动释放。队列上限仅限制后台并发请求。
    pub fn sync_targets<'a>(&mut self, targets: impl Iterator<Item = &'a str>) {
        let targets: Vec<_> = targets.collect();
        let active: HashSet<_> = targets.iter().copied().collect();
        self.cache.retain(|key, _| active.contains(key.as_str()));
        self.waiting.retain(|key| active.contains(key.as_str()));
        for target in targets {
            if !self.cache.contains_key(target) {
                self.cache.insert(target.to_owned(), IconEntry::default());
                self.enqueue(target.to_owned());
            }
        }
        self.submit_waiting();
    }

    fn enqueue(&mut self, target: String) {
        if !self.pending.contains(&target) && !self.waiting.contains(&target) {
            self.waiting.push_back(target);
        }
    }

    pub fn retry_failed(&mut self) {
        let now = Instant::now();
        let due: Vec<_> = self
            .cache
            .iter()
            .filter(|(_, entry)| entry.retry_at.is_some_and(|at| at <= now))
            .map(|(target, _)| target.clone())
            .collect();
        for target in due {
            self.enqueue(target);
        }
        self.submit_waiting();
    }

    pub fn has_failed(&self) -> bool {
        self.cache.values().any(|entry| entry.retry_at.is_some())
    }

    /// 后台结果返回后继续提交等待项，避免启动时队列满导致后续图标永久漏取。
    fn submit_waiting(&mut self) {
        let Some(sender) = &self.request else { return };
        while self.pending.len() < MAX_IN_FLIGHT {
            let Some(target) = self.waiting.pop_front() else {
                break;
            };
            if sender.try_send(target.clone()).is_err() {
                self.waiting.push_front(target);
                break;
            }
            self.pending.push(target);
        }
    }

    pub fn bitmap(
        &mut self,
        canvas: &Canvas,
        target: &str,
    ) -> windows::core::Result<Option<ID2D1Bitmap1>> {
        let generation = canvas.device_generation();
        if self.generation != Some(generation) {
            self.clear_bitmaps();
            self.generation = Some(generation);
        }
        let Some(entry) = self.cache.get_mut(target) else {
            return Ok(None);
        };
        if entry.bitmap.is_none()
            && let Some(image) = &entry.image
        {
            entry.bitmap = Some(canvas.bitmap(
                D2D_SIZE_U {
                    width: image.width,
                    height: image.height,
                },
                &image.pixels,
            )?);
        }
        Ok(entry.bitmap.clone())
    }

    pub fn dominant_rgb(&self, target: &str) -> Option<[u8; 3]> {
        self.cache.get(target)?.dominant_rgb
    }

    pub fn clear_bitmaps(&mut self) {
        for entry in self.cache.values_mut() {
            entry.bitmap = None;
        }
        self.generation = None;
    }

    pub fn collect(&mut self) -> bool {
        let mut changed = false;
        for (target, icon, fallback) in self.result.try_iter() {
            self.pending.retain(|key| key != &target);
            if let Some(entry) = self.cache.get_mut(&target) {
                *entry = IconEntry::loaded(icon, fallback);
                changed = true;
            }
        }
        self.submit_waiting();
        changed
    }
}

impl Drop for Icons {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        self.request.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn load(directory: &Path, target: &str, com: &mut Option<bool>, edge: usize) -> Option<ArtworkBitmap> {
    let target = target_path(target);
    let mut hash = DefaultHasher::new();
    DISK_FORMAT.hash(&mut hash);
    edge.hash(&mut hash);
    target.hash(&mut hash);
    fs::metadata(&target)
        .and_then(|file| file.modified())
        .ok()
        .hash(&mut hash);
    let file = directory.join(format!("{:016x}.bgra", hash.finish()));
    let mut pixels = Vec::new();
    let bytes = edge * edge * 4;
    if let Ok(cached) = File::open(&file)
        && cached
            .take((bytes + 1) as u64)
            .read_to_end(&mut pixels)
            .is_ok()
        && pixels.len() == bytes
    {
        if let Ok(handle) = fs::OpenOptions::new().write(true).open(&file) {
            let _ = handle.set_modified(SystemTime::now());
        }
        return Some(bitmap(pixels, edge));
    }

    let pixels = extract(&target, com, edge)?;
    if fs::create_dir_all(directory).is_ok() && AppConfig::atomic_write(&file, &pixels).is_ok() {
        prune(directory);
    }
    Some(bitmap(pixels, edge))
}

fn bitmap(pixels: Vec<u8>, edge: usize) -> ArtworkBitmap {
    ArtworkBitmap {
        width: edge as u32,
        height: edge as u32,
        pixels,
    }
}

fn prune(directory: &Path) {
    let Ok(directory) = fs::read_dir(directory) else {
        return;
    };
    let mut files: Vec<(Option<SystemTime>, PathBuf)> = directory
        .flatten()
        .filter(|entry| {
            entry
                .path()
                .extension()
                .is_some_and(|extension| extension == "bgra")
        })
        .map(|entry| {
            (
                entry.metadata().and_then(|file| file.modified()).ok(),
                entry.path(),
            )
        })
        .collect();
    files.sort_unstable();
    let remove = files.len().saturating_sub(DISK_CAPACITY);
    for (_, path) in files.into_iter().take(remove) {
        let _ = fs::remove_file(path);
    }
}

struct ShellBitmap(HBITMAP);

impl Drop for ShellBitmap {
    fn drop(&mut self) {
        let _ = unsafe { DeleteObject(self.0) };
    }
}

struct OwnedIcon(HICON);

impl Drop for OwnedIcon {
    fn drop(&mut self) {
        let _ = unsafe { DestroyIcon(self.0) };
    }
}

fn read_bitmap(hbm: HBITMAP) -> Option<(Vec<u8>, usize, usize)> {
    unsafe {
        let mut native = BITMAP::default();
        if GetObjectW(
            hbm,
            size_of::<BITMAP>() as i32,
            Some((&mut native as *mut BITMAP).cast()),
        ) == 0
            || !(1..=256).contains(&native.bmWidth)
            || !(1..=256).contains(&native.bmHeight)
        {
            return None;
        }
        let (width, height) = (native.bmWidth as usize, native.bmHeight as usize);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: native.bmWidth,
                biHeight: -native.bmHeight,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u8; width * height * 4];
        let dc = GetDC(HWND::default());
        if dc.0.is_null() {
            return None;
        }
        let copied = GetDIBits(
            dc,
            hbm,
            0,
            height as u32,
            Some(pixels.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        let _ = ReleaseDC(HWND::default(), dc);
        if copied != height as i32 {
            return None;
        }
        Some((pixels, width, height))
    }
}

fn icon_to_pixels(icon: OwnedIcon, edge: usize) -> Option<Vec<u8>> {
    let mut info = ICONINFO::default();
    // SAFETY: icon 在读取过程中有效，返回的位图由 ShellBitmap 释放。
    unsafe { GetIconInfo(icon.0, &mut info) }.ok()?;
    let color = (!info.hbmColor.is_invalid()).then(|| ShellBitmap(info.hbmColor));
    let mask = (!info.hbmMask.is_invalid()).then(|| ShellBitmap(info.hbmMask));
    let (mut pixels, width, height) = read_bitmap(color?.0)?;
    if pixels.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0) {
        // 旧式 PE 图标的透明度存放在 AND 掩码中，颜色位图的 alpha 可能全为 0。
        let (mask, mask_width, mask_height) = read_bitmap(mask?.0)?;
        if (width, height) != (mask_width, mask_height) {
            return None;
        }
        for (pixel, mask) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(mask.as_chunks::<4>().0) {
            if mask[0] == 0 {
                pixel[3] = 255;
            } else {
                pixel.fill(0);
            }
        }
    }
    downscale(&mut pixels, width, height, edge)
}

fn stock_icon(id: SHSTOCKICONID, edge: usize) -> Option<Vec<u8>> {
    let mut info = SHSTOCKICONINFO {
        cbSize: size_of::<SHSTOCKICONINFO>() as u32,
        ..Default::default()
    };
    unsafe { SHGetStockIconInfo(id, SHGSI_ICON, &mut info) }.ok()?;
    (!info.hIcon.is_invalid())
        .then(|| OwnedIcon(info.hIcon))
        .and_then(|icon| icon_to_pixels(icon, edge))
}

/// Fast zero-COM path for `.exe`/`.dll`/`.ico` PE resources so Shell Thumbnail
/// Cache (`windows.storage.dll` / `thumbcache.dll`) is only loaded when needed.
fn extract_pe_icon(target: &str, edge: usize) -> Option<Vec<u8>> {
    let ext = Path::new(target).extension()?.to_str()?;
    if !ext.eq_ignore_ascii_case("exe")
        && !ext.eq_ignore_ascii_case("dll")
        && !ext.eq_ignore_ascii_case("ico")
    {
        return None;
    }
    let name = wide(target);
    if name.len() > 260 {
        return None;
    }
    let mut path_buf = [0u16; 260];
    path_buf[..name.len()].copy_from_slice(&name);
    unsafe {
        let mut icon = HICON::default();
        let count = PrivateExtractIconsW(
            &path_buf,
            0,
            256,
            256,
            Some(std::slice::from_mut(&mut icon)),
            None,
            0,
        );
        if count == 0 || icon.is_invalid() {
            return None;
        }
        icon_to_pixels(OwnedIcon(icon), edge)
    }
}

fn extract(target: &str, com: &mut Option<bool>, edge: usize) -> Option<Vec<u8>> {
    if let Some(pixels) = extract_pe_icon(target, edge) {
        return Some(pixels);
    }
    let initialized = *com
        .get_or_insert_with(|| unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok());
    if !initialized {
        return None;
    }
    shell_icon(target, edge).or_else(|| {
        // 虚拟文件夹解析偶发失败时使用对应的系统图标，避免显示通用应用占位符。
        if target.eq_ignore_ascii_case("shell:MyComputerFolder") {
            return stock_icon(SIID_DESKTOPPC, edge);
        }
        if target.eq_ignore_ascii_case("shell:RecycleBinFolder") {
            return stock_icon(SIID_RECYCLER, edge);
        }
        let (path, id) = shortcut_identity(target)?;
        path.as_deref()
            .and_then(|path| extract_pe_icon(path, edge).or_else(|| shell_icon(path, edge)))
            .or_else(|| shell_icon(&format!("shell:AppsFolder\\{}", id?), edge))
    })
}

fn shell_icon(target: &str, edge: usize) -> Option<Vec<u8>> {
    let name = wide(target);
    shell_bitmap(&name, edge).or_else(|| {
        let mut info = SHFILEINFOW::default();
        let found = unsafe {
            SHGetFileInfoW(
                PCWSTR(name.as_ptr()),
                Default::default(),
                Some(&mut info),
                size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON,
            )
        };
        if found == 0 || info.hIcon.is_invalid() {
            return None;
        }
        icon_to_pixels(OwnedIcon(info.hIcon), edge)
    })
}

fn shell_bitmap(name: &[u16], edge: usize) -> Option<Vec<u8>> {
    unsafe {
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(PCWSTR(name.as_ptr()), None).ok()?;
        let image = ShellBitmap(
            factory
                .GetImage(
                    SIZE { cx: 256, cy: 256 },
                    SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK,
                )
                .ok()?,
        );
        let (mut pixels, width, height) = read_bitmap(image.0)?;
        downscale(&mut pixels, width, height, edge)
    }
}

fn downscale(source: &mut [u8], width: usize, height: usize, edge: usize) -> Option<Vec<u8>> {
    // Shell 可能给小图标添加占满画布的半透明边框。仅当主体明显偏小时
    // 忽略边框，普通图标和整体半透明图标保留原始可见范围。
    let mut core = (width, height, 0usize, 0usize);
    let mut solid = 0;
    let (mut left, mut top, mut right, mut bottom) = (width, height, 0, 0);
    for (i, pixel) in source
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .filter(|(_, pixel)| pixel[3] != 0)
    {
        let (x, y) = (i % width, i / width);
        if pixel[3] >= 96 {
            core.0 = core.0.min(x);
            core.1 = core.1.min(y);
            core.2 = core.2.max(x + 1);
            core.3 = core.3.max(y + 1);
            solid += 1;
        }
        left = left.min(x);
        top = top.min(y);
        right = right.max(x + 1);
        bottom = bottom.max(y + 1);
    }
    if right == 0 {
        return None;
    }
    if solid >= 16 && (core.2 - core.0).max(core.3 - core.1) * 2 <= width.max(height) {
        (left, top, right, bottom) = core;
    }
    // 仅校正留白明显过大的画布，普通图标继续保留资源原有留白。
    let visible_edge = (right - left).max(bottom - top);
    if visible_edge * 3 <= width.max(height) * 2 {
        let padding = (visible_edge / 10).max(1);
        left = left.saturating_sub(padding);
        top = top.saturating_sub(padding);
        right = (right + padding).min(width);
        bottom = (bottom + padding).min(height);
    } else {
        (left, top, right, bottom) = (0, 0, width, height);
    }
    let straight = source
        .as_chunks::<4>()
        .0
        .iter()
        .any(|p| p[..3].iter().any(|&c| c > p[3]));
    if straight {
        for pixel in source.as_chunks_mut::<4>().0 {
            let alpha = u16::from(pixel[3]);
            for color in &mut pixel[..3] {
                *color = ((u16::from(*color) * alpha + 127) / 255) as u8;
            }
        }
    }
    let (crop_width, crop_height) = (right - left, bottom - top);
    let scale = edge as f32 / crop_width.max(crop_height) as f32;
    let (scaled_w, scaled_h) = (
        ((crop_width as f32 * scale).round() as usize).max(1),
        ((crop_height as f32 * scale).round() as usize).max(1),
    );
    let mut pixels = vec![0; edge * edge * 4];
    // 小尺寸资源在预乘透明度空间做双线性插值，避免放大后产生方块与黑边。
    if scale > 1.0 {
        let axis = |pos: usize, src: usize, dst: usize| {
            let value = ((pos as f32 + 0.5) * src as f32 / dst as f32 - 0.5)
                .clamp(0.0, (src - 1) as f32);
            let lo = value as usize;
            (lo, (lo + 1).min(src - 1), value.fract())
        };
        for y in 0..scaled_h {
            let (y0, y1, fy) = axis(y, crop_height, scaled_h);
            for x in 0..scaled_w {
                let (x0, x1, fx) = axis(x, crop_width, scaled_w);
                let offset = ((y + (edge - scaled_h) / 2) * edge + x + (edge - scaled_w) / 2) * 4;
                for c in 0..4 {
                    let row = |sy: usize| {
                        let start = ((top + sy) * width + left) * 4 + c;
                        source[start + x0 * 4] as f32 * (1.0 - fx) + source[start + x1 * 4] as f32 * fx
                    };
                    pixels[offset + c] = (row(y0) * (1.0 - fy) + row(y1) * fy).round() as u8;
                }
            }
        }
        return Some(pixels);
    }
    for y in 0..scaled_h {
        for x in 0..scaled_w {
            let sx = x * crop_width / scaled_w;
            let sy = y * crop_height / scaled_h;
            let edge_x = ((x + 1) * crop_width / scaled_w).max(sx + 1);
            let edge_y = ((y + 1) * crop_height / scaled_h).max(sy + 1);
            let mut totals = [0u32; 4];
            for row in sy..edge_y {
                for col in sx..edge_x {
                    for (sum, sample) in totals
                        .iter_mut()
                        .zip(&source[((top + row) * width + left + col) * 4..][..4])
                    {
                        *sum += u32::from(*sample);
                    }
                }
            }
            let samples = ((edge_x - sx) * (edge_y - sy)) as u32;
            let offset = ((y + (edge - scaled_h) / 2) * edge + x + (edge - scaled_w) / 2) * 4;
            for (pixel, value) in pixels[offset..][..4].iter_mut().zip(totals) {
                *pixel = (value / samples) as u8;
            }
        }
    }
    Some(pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_icons_survive_across_docks_beyond_the_worker_queue_limit() {
        let (request, work) = mpsc::sync_channel(MAX_IN_FLIGHT);
        let (completed, result) = mpsc::channel();
        let mut icons = Icons {
            cache: HashMap::new(),
            generation: None,
            pending: Vec::new(),
            waiting: VecDeque::new(),
            request: Some(request),
            result,
            stopping: Arc::new(AtomicBool::new(false)),
            worker: None,
        };
        let first: Vec<_> = (0..40).map(|i| format!("bottom-{i}")).collect();
        let second: Vec<_> = (0..40).map(|i| format!("right-{i}")).collect();
        icons.sync_targets(
            first
                .iter()
                .chain(&second)
                .chain(&first)
                .map(String::as_str),
        );
        let placeholder = Arc::new(bitmap(vec![0; BYTES], EDGE));
        for _ in 0..2 {
            for target in work.try_iter() {
                completed
                    .send((target, Some(Arc::clone(&placeholder)), None))
                    .unwrap();
            }
            assert!(icons.collect());
        }
        assert_eq!(icons.cache.len(), 80);
        for target in first.iter().chain(&second) {
            assert!(icons.cache[target].image.is_some(), "missing {target}");
        }
        assert!(icons.pending.is_empty());
        assert!(icons.waiting.is_empty());

        // 取消固定时释放图标，并忽略移除后迟到的后台结果。
        icons.sync_targets(second.iter().map(String::as_str));
        completed
            .send((first[0].clone(), Some(placeholder), None))
            .unwrap();
        assert!(!icons.collect());
        assert_eq!(icons.cache.len(), second.len());
        assert!(
            second
                .iter()
                .all(|target| icons.cache[target].image.is_some())
        );
    }

    #[test]
    fn icon_output_is_centered_and_premultiplied() {
        let pixels = downscale(&mut [255, 30, 10, 128, 0, 0, 0, 0], 2, 1, EDGE).unwrap();
        assert_eq!(pixels.len(), BYTES);
        assert_eq!(&pixels[..4], &[0; 4]);
        assert!(pixels.as_chunks::<4>().0.contains(&[128, 15, 5, 128]));
    }

    #[test]
    fn tiny_icon_is_enlarged_within_its_transparent_canvas() {
        let mut source = vec![0; BYTES];
        for y in 36..44 {
            for x in 36..44 {
                let offset = (y * EDGE + x) * 4;
                source[offset..offset + 4].copy_from_slice(&[0, 255, 0, 255]);
            }
        }
        let pixels = downscale(&mut source, EDGE, EDGE, EDGE).unwrap();
        let row = &pixels[EDGE * (EDGE / 2) * 4..][..EDGE * 4];
        assert_eq!(
            row.as_chunks::<4>().0.iter().filter(|pixel| pixel[3] >= 128).count(),
            64
        );
        assert_eq!(&row[..4], &[0; 4]);
        assert!(downscale(&mut vec![0; BYTES], EDGE, EDGE, EDGE).is_none());
    }

    #[test]
    fn shell_frame_does_not_shrink_small_icons_or_crop_translucent_artwork() {
        let mut source = vec![0; BYTES];
        for (i, pixel) in source.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, y) = (i % EDGE, i / EDGE);
            if x == 0 || y == 0 || x == EDGE - 1 || y == EDGE - 1 {
                pixel[3] = 51;
            } else if (33..47).contains(&x) && (33..47).contains(&y) {
                pixel[3] = 255;
            }
        }
        let pixels = downscale(&mut source, EDGE, EDGE, EDGE).unwrap();
        assert!(pixels.as_chunks::<4>().0.iter().filter(|p| p[3] >= 128).count() >= 64 * 64);
        let mut translucent = [10, 20, 30, 51].repeat(EDGE * EDGE);
        let pixels = downscale(&mut translucent, EDGE, EDGE, EDGE).unwrap();
        assert_eq!(pixels, translucent);
    }

    #[test]
    fn thin_icon_stays_centered_at_all_sizes() {
        for edge in [80, 128, 192, 256] {
            let mut source = [40, 80, 120, 255].repeat(8 * 64);
            let data = downscale(&mut source, 8, 64, edge).unwrap();
            let row = &data.as_chunks::<4>().0[edge * (edge / 2)..][..edge];
            let start = (edge - edge / 8) / 2;
            assert_eq!(row.iter().position(|p| p[3] > 0), Some(start));
            assert_eq!(row.iter().filter(|p| p[3] > 0).count(), edge / 8);
        }
    }

    #[test]
    fn cache_separates_sizes_and_recovers_from_truncation() {
        let directory = std::env::temp_dir().join(format!(
            "lumi-dock-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos()
        ));
        fs::create_dir(&directory).unwrap();
        let mut com = None;
        let cold = load(&directory, "explorer.exe", &mut com, 80).unwrap();
        let file = fs::read_dir(&directory).unwrap().next().unwrap().unwrap().path();
        let larger = load(&directory, "explorer.exe", &mut com, 128).unwrap();
        assert_eq!(larger.width, 128);
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 2);
        fs::write(&file, [0; 8]).unwrap();
        for _ in 0..2 {
            let image = load(&directory, "explorer.exe", &mut com, 80).unwrap();
            assert_eq!(image.pixels, cold.pixels);
        }
        assert_eq!(fs::metadata(file).unwrap().len(), BYTES as u64);
        if com == Some(true) {
            // SAFETY: 与当前测试线程的 COM 初始化配对。
            unsafe { CoUninitialize() };
        }
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn raster_sizes_and_premultiplied_edges() {
        for (required, edge) in [(60, 80), (81, 128), (144, 192), (320, 256)] {
            assert_eq!(raster_edge(required), edge);
            let mut source = [255, 0, 0, 255, 0, 0, 0, 0];
            let data = downscale(&mut source, 2, 1, edge).unwrap();
            assert_eq!(data.len(), edge * edge * 4);
            let pixels = data.as_chunks::<4>().0;
            assert!(pixels.iter().all(|p| p[0] == p[3]));
            assert!(pixels.iter().any(|p| (1..255).contains(&p[3])));
        }
    }

    #[test]
    fn windows_generic_application_icon_is_available() {
        assert!(stock_icon(SIID_APPLICATION, EDGE).is_some());
    }

    #[test]
    fn windows_shell_items_produce_visible_icons() {
        let mut com = None;
        let results = [
            "explorer.exe",
            "shell:MyComputerFolder",
            "shell:RecycleBinFolder",
        ]
        .map(|target| (target, extract(&target_path(target), &mut com, EDGE)));
        if com == Some(true) {
            unsafe { CoUninitialize() };
        }
        for (target, result) in results {
            assert!(result.is_some_and(|data| data.as_chunks::<4>().0.iter().any(|p| p[3] != 0)), "{target}");
        }
    }
}
