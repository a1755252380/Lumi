//! 桌面壁纸 W3C 标准 `backdrop-filter: blur() saturate()` 预烘焙与屏幕坐标映射缓存。
//!
//! Windows 11 下传统 `ACCENT_ENABLE_BLURBEHIND` 模糊极弱且无法区分 `18px` 毛玻璃与 `42px` 云母，
//! 而 `ACCENT_ENABLE_ACRYLICBLURBEHIND` 不遵守 `SetWindowRgn` 会在圆角外残留直角框。
//! 对于贴合桌面壁纸的桌面小组件及独立桌面编辑器预览，直接按显示器比例将当前系统壁纸做
//! W3C Filter Effects 标准 3-pass Clamp-to-Edge 高斯模糊与 sRGB 饱和度矩阵预烘焙，
//! 绘制时按卡片在显示器上的真实坐标用 Direct2D 抗锯齿圆角画刷采样，实现与 HTML/CSS 原型 1:1 光学一致。

use std::{
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant, SystemTime},
};

use windows::{
    Win32::{
        Foundation::{BOOL, HWND, LPARAM},
        Graphics::Direct2D::{Common::D2D_SIZE_U, ID2D1Bitmap1},
        System::Threading::GetCurrentProcessId,
        UI::WindowsAndMessaging::{
            EnumChildWindows, EnumWindows, FindWindowW, GetWindowThreadProcessId,
            SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
        },
    },
    core::w,
};

use crate::canvas::Canvas;
#[path = "wallpaper_monitor.rs"]
mod monitor;
pub use monitor::{MonitorScope, monitor_generation, monitor_scope};

/// 卡片在显示器完整屏幕坐标系（DIP）中的采样视口。
#[derive(Clone, Copy, Debug)]
pub struct WallpaperViewport {
    /// 显示器完整宽高（DIP，对应 `monitor.area`）。
    pub monitor_size: [f32; 2],
    /// 当前卡片局部原点 `(0, 0)` 在显示器完整坐标系中的偏移（DIP）。
    pub card_origin: [f32; 2],
    /// 当前卡片局部坐标到屏幕 DIP 的缩放倍数（`area.w / base_w * zoom`）。
    pub card_scale: f32,
}

#[derive(Clone, PartialEq, Eq)]
struct WallpaperKey {
    path: String,
    modified: Option<SystemTime>,
    len: u64,
    aspect_q: u32,
}

pub(crate) struct BakedWallpaper {
    pub generation: u64,
    pub width: u32,
    pub height: u32,
    /// `[liquid_dark, liquid_light, glass_dark, glass_light, mica_dark, mica_light, obsidian]` 预乘 BGRA8 像素。
    pub variants: [Vec<u8>; 7],
}

pub(crate) struct DeviceWallpaperCache {
    pub generation: u64,
    pub bitmaps: [Option<ID2D1Bitmap1>; 7],
}

struct GlobalState {
    last_check: Option<Instant>,
    key: Option<WallpaperKey>,
    baked: Option<Arc<BakedWallpaper>>,
    live_check: Option<(Instant, bool)>,
}

static GLOBAL: OnceLock<Mutex<GlobalState>> = OnceLock::new();

fn state() -> &'static Mutex<GlobalState> {
    GLOBAL.get_or_init(|| {
        Mutex::new(GlobalState {
            last_check: None,
            key: None,
            baked: None,
            live_check: None,
        })
    })
}

/// 检测桌面壳层（`Progman` / `WorkerW`）下是否挂载了第三方动态壁纸渲染窗口（如 Wallpaper Engine）。
/// 结果缓存 2 秒，避免频繁枚举窗口。
pub fn has_live_wallpaper() -> bool {
    let now = Instant::now();
    if let Ok(guard) = state().lock()
        && let Some((at, cached)) = guard.live_check
        && now.saturating_duration_since(at) < Duration::from_secs(2)
    {
        return cached;
    }
    let live = detect_live_wallpaper_uncached();
    if let Ok(mut guard) = state().lock() {
        guard.live_check = Some((now, live));
    }
    live
}

fn detect_live_wallpaper_uncached() -> bool {
    unsafe {
        let Ok(progman) = FindWindowW(w!("Progman"), None) else {
            return false;
        };
        if progman.0.is_null() {
            return false;
        }
        let mut explorer_pid = 0u32;
        GetWindowThreadProcessId(progman, Some(&mut explorer_pid));
        if explorer_pid == 0 {
            return false;
        }
        let self_pid = GetCurrentProcessId();

        #[repr(C)]
        struct Probe {
            explorer_pid: u32,
            self_pid: u32,
            found_foreign: bool,
        }

        unsafe extern "system" fn check_child(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let probe = unsafe { &mut *(lparam.0 as *mut Probe) };
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
            if pid != 0 && pid != probe.explorer_pid && pid != probe.self_pid {
                probe.found_foreign = true;
                return BOOL(0);
            }
            BOOL(1)
        }

        let mut probe = Probe {
            explorer_pid,
            self_pid,
            found_foreign: false,
        };
        let _ = EnumChildWindows(
            progman,
            Some(check_child),
            LPARAM((&mut probe as *mut Probe) as isize),
        );
        if probe.found_foreign {
            return true;
        }

        // 部分动态壁纸挂载在独立 WorkerW 下。
        unsafe extern "system" fn check_top(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let mut cls = [0u16; 32];
            let n = unsafe {
                windows::Win32::UI::WindowsAndMessaging::GetClassNameW(hwnd, &mut cls)
            } as usize;
            if n == 7 && String::from_utf16_lossy(&cls[..n]) == "WorkerW" {
                let _ = unsafe { EnumChildWindows(hwnd, Some(check_child), lparam) };
                let probe = unsafe { &*(lparam.0 as *const Probe) };
                if probe.found_foreign {
                    return BOOL(0);
                }
            }
            BOOL(1)
        }
        let _ = EnumWindows(
            Some(check_top),
            LPARAM((&mut probe as *mut Probe) as isize),
        );
        probe.found_foreign
    }
}

/// 在当前 `Canvas` 上将预烘焙壁纸折射底图精确填充到任意 G2 超椭圆路径几何中。
pub(crate) fn fill_refracted_wallpaper_geometry(
    canvas: &Canvas,
    geo: &windows::Win32::Graphics::Direct2D::ID2D1Geometry,
    viewport: WallpaperViewport,
    light: bool,
    material: &str,
    alpha: f32,
) -> windows::core::Result<bool> {
    if alpha <= 0.001 || viewport.monitor_size[0] <= 1.0 || viewport.monitor_size[1] <= 1.0 {
        return Ok(false);
    }
    let Some(baked) = acquire_baked(viewport.monitor_size) else {
        return Ok(false);
    };
    let variant = match material {
        "mica" | "acrylic" => 4,
        "glass" => 2,
        "obsidian" => 6,
        _ => 0,
    } + usize::from(light && material != "obsidian");
    let bitmap = canvas.wallpaper_bitmap(&baked, variant)?;
    canvas.draw_wallpaper_brush_geometry(&bitmap, geo, viewport, alpha)?;
    Ok(true)
}

/// 只有无界组件也需要采样时，后台预热现有壁纸缓存。轮询仅比较代次，不在 UI 线程解码。
pub fn contrast_generation(size: [f32; 2]) -> u64 {
    if let Some(image) = monitor::active() {
        return image.map_or(0, |b| b.generation);
    }
    static LOADING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    use std::sync::atomic::Ordering;
    let Ok(cache) = state().try_lock() else {
        return LOADING_GENERATION;
    };
    let generation = cache.baked.as_ref().map_or(0, |b| b.generation);
    let stale = cache
        .last_check
        .is_none_or(|t| t.elapsed() >= Duration::from_secs(5));
    drop(cache);
    if stale && !LOADING.swap(true, Ordering::AcqRel) {
        let result = std::thread::Builder::new()
            .name("lumi-widget-wallpaper".into())
            .spawn(move || {
                let _ = acquire_baked(size);
                LOADING.store(false, Ordering::Release);
            });
        if result.is_err() {
            LOADING.store(false, Ordering::Release);
        }
    }
    generation
}

pub const LOADING_GENERATION:u64=u64::MAX;

/// 采样卡片正下方 9×9 局部壁纸网格，返回中位数/P10/P90 WCAG 亮度、高频纹理复杂度、综合干扰度与环境主色。
pub fn sample_local_wallpaper(
    vp: WallpaperViewport,
    dimensions: [f32; 2],
) -> Option<crate::surface::LocalWallpaperSample> {
    let image = match monitor::active() {
        Some(image) => image?,
        None => Arc::clone(state().lock().ok()?.baked.as_ref()?),
    };
    Some(sample_local_from_baked(&image, vp, dimensions))
}

/// 静态壁纸首帧采样：若预烘焙缓存尚未建立，立即触发 `acquire_baked` 确保第 1 帧即可获得真实干扰度与双端亮度。
pub(crate) fn sample_local_wallpaper_or_bake(
    vp: WallpaperViewport,
    dimensions: [f32; 2],
) -> Option<crate::surface::LocalWallpaperSample> {
    let image = acquire_baked(vp.monitor_size)?;
    Some(sample_local_from_baked(&image, vp, dimensions))
}

fn sample_local_from_baked(
    image: &BakedWallpaper,
    vp: WallpaperViewport,
    dimensions: [f32; 2],
) -> crate::surface::LocalWallpaperSample {
    const GRID: usize = 9;
    const COUNT: usize = GRID * GRID;
    let mut grid = [0.0f32; COUNT];
    let mut r_sum = 0u32;
    let mut g_sum = 0u32;
    let mut b_sum = 0u32;
    let coordinate = |axis: usize, n: usize, span: u32| {
        let dip = vp.card_origin[axis]
            + dimensions[axis] * vp.card_scale * (n as f32 + 0.5) / GRID as f32;
        ((dip / vp.monitor_size[axis].max(1.0) * span as f32).max(0.0) as usize)
            .min(span.saturating_sub(1) as usize)
    };
    for (idx, out) in grid.iter_mut().enumerate() {
        let x = coordinate(0, idx % GRID, image.width);
        let y = coordinate(1, idx / GRID, image.height);
        let start = 4 * (y * image.width as usize + x);
        let p = &image.variants[0][start..start + 3];
        let rgb = [p[2], p[1], p[0]];
        r_sum += u32::from(rgb[0]);
        g_sum += u32::from(rgb[1]);
        b_sum += u32::from(rgb[2]);
        *out = crate::surface::relative_luminance(rgb);
    }
    // 统计全部 4-邻接边（72 水平 + 72 垂直）的亮度差均值，识别树叶/建筑等高频杂乱纹理。
    let mut edge_sum = 0.0f32;
    let mut edge_count = 0u32;
    for y in 0..GRID {
        for x in 0..GRID {
            let cur = grid[y * GRID + x];
            if x + 1 < GRID {
                edge_sum += (cur - grid[y * GRID + x + 1]).abs();
                edge_count += 1;
            }
            if y + 1 < GRID {
                edge_sum += (cur - grid[(y + 1) * GRID + x]).abs();
                edge_count += 1;
            }
        }
    }
    let edge_complexity = if edge_count > 0 {
        edge_sum / edge_count as f32
    } else {
        0.0
    };
    let mut sorted = grid;
    sorted.sort_by(f32::total_cmp);
    let luma_p10 = sorted[8];
    let luma = sorted[40];
    let luma_p90 = sorted[72];
    let luma_spread = (luma_p90 - luma_p10).clamp(0.0, 1.0);
    let clutter_score = crate::surface::compute_clutter_score(luma_spread, edge_complexity);
    crate::surface::LocalWallpaperSample {
        luma,
        is_light: luma >= 0.42,
        tint_rgb: [
            (r_sum / COUNT as u32) as u8,
            (g_sum / COUNT as u32) as u8,
            (b_sum / COUNT as u32) as u8,
        ],
        luma_p10,
        luma_p90,
        luma_spread,
        edge_complexity,
        clutter_score,
    }
}

fn acquire_baked(monitor_size: [f32; 2]) -> Option<Arc<BakedWallpaper>> {
    if let Some(image) = monitor::active() {
        return image;
    }
    let aspect = (monitor_size[0] / monitor_size[1].max(1.0)).clamp(0.5, 4.0);
    let aspect_q = (aspect * 100.0).round() as u32;
    let now = Instant::now();

    {
        let guard = state().lock().ok()?;
        if let Some(last) = guard.last_check
            && now.saturating_duration_since(last) < Duration::from_millis(2400)
            && guard.key.as_ref().is_some_and(|k| k.aspect_q == aspect_q)
            && let Some(baked) = &guard.baked
        {
            return Some(Arc::clone(baked));
        }
    }

    let key = wallpaper_key(query_wallpaper_path(), monitor_size);
    {
        let mut guard = state().lock().ok()?;
        guard.last_check = Some(now);
        if guard.key.as_ref() == Some(&key) {
            return guard.baked.as_ref().map(Arc::clone);
        }
    }

    let baked = bake(&key, monitor_size);
    let mut guard = state().lock().ok()?;
    guard.key = Some(key);
    guard.baked = baked.clone();
    baked
}

fn wallpaper_key(path: String, monitor_size: [f32; 2]) -> WallpaperKey {
    let aspect_q =
        ((monitor_size[0] / monitor_size[1].max(1.)).clamp(0.5, 4.) * 100.).round() as u32;

    let meta = (!path.is_empty())
        .then(|| std::fs::metadata(&path).ok())
        .flatten();
    let modified = meta.as_ref().and_then(|m| m.modified().ok());
    let len = meta.as_ref().map_or(0, |m| m.len());
    WallpaperKey {
        path,
        modified,
        len,
        aspect_q,
    }
}

fn bake(key: &WallpaperKey, monitor_size: [f32; 2]) -> Option<Arc<BakedWallpaper>> {
    let aspect = (monitor_size[0] / monitor_size[1].max(1.0)).clamp(0.5, 4.0);
    let tex_w = 480u32;
    let tex_h = ((tex_w as f32 / aspect).round() as u32).clamp(180, 540);
    let base_rgb = load_scaled_wallpaper_rgb(&key.path, tex_w, tex_h)?;
    let scale_ratio = tex_w as f32 / monitor_size[0].max(640.0);
    let variants = bake_variants(&base_rgb,tex_w,tex_h,scale_ratio);

    // 多屏设备纹理与旧全局缓存共用代号空间，避免同版本误命中。
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let generation = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let arc = Arc::new(BakedWallpaper {
        generation,
        width: tex_w,
        height: tex_h,
        variants,
    });
    Some(arc)
}

fn query_wallpaper_path() -> String {
    let mut buf = [0u16; 520];
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr().cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
    };
    if ok {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..len]);
        if !s.is_empty() && std::path::Path::new(&s).exists() {
            return s;
        }
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        let transcoded = std::path::Path::new(&appdata)
            .join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
        if transcoded.exists() {
            return transcoded.to_string_lossy().into_owned();
        }
    }
    String::new()
}

fn load_scaled_wallpaper_rgb(
    path: &str,
    target_w: u32,
    target_h: u32,
) -> Option<Vec<[f32; 3]>> {
    let mut candidates = Vec::new();
    if !path.is_empty() {
        candidates.push(path.to_owned());
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        let transcoded = std::path::Path::new(&appdata)
            .join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
        let tc = transcoded.to_string_lossy().into_owned();
        if !candidates.iter().any(|p| p.eq_ignore_ascii_case(&tc)) && transcoded.exists() {
            candidates.push(tc);
        }
    }

    let decoded = candidates.into_iter().find_map(|candidate| {
        let bytes = std::fs::read(&candidate).ok()?;
        image::load_from_memory(&bytes).ok()
    })?;

    let rgb = decoded.to_rgb8();
    let (src_w, src_h) = rgb.dimensions();
    if src_w == 0 || src_h == 0 {
        return None;
    }
    // 按 Windows 默认 Fill（居中裁剪铺满）映射到目标屏幕宽高比。
    let scale = (target_w as f32 / src_w as f32).max(target_h as f32 / src_h as f32);
    let crop_w = (target_w as f32 / scale).min(src_w as f32);
    let crop_h = (target_h as f32 / scale).min(src_h as f32);
    let x0 = (src_w as f32 - crop_w) * 0.5;
    let y0 = (src_h as f32 - crop_h) * 0.5;

    let raw = rgb.as_raw();
    let mut out = Vec::with_capacity((target_w * target_h) as usize);
    for ty in 0..target_h {
        let sy = (y0 + (ty as f32 + 0.5) * crop_h / target_h as f32 - 0.5)
            .clamp(0.0, (src_h - 1) as f32);
        let iy0 = sy.floor() as u32;
        let iy1 = (iy0 + 1).min(src_h - 1);
        let fy = sy - iy0 as f32;
        for tx in 0..target_w {
            let sx = (x0 + (tx as f32 + 0.5) * crop_w / target_w as f32 - 0.5)
                .clamp(0.0, (src_w - 1) as f32);
            let ix0 = sx.floor() as u32;
            let ix1 = (ix0 + 1).min(src_w - 1);
            let fx = sx - ix0 as f32;

            let sample = |x: u32, y: u32| -> [f32; 3] {
                let idx = ((y * src_w + x) * 3) as usize;
                [
                    raw[idx] as f32,
                    raw[idx + 1] as f32,
                    raw[idx + 2] as f32,
                ]
            };
            let p00 = sample(ix0, iy0);
            let p10 = sample(ix1, iy0);
            let p01 = sample(ix0, iy1);
            let p11 = sample(ix1, iy1);
            let mut c = [0.0f32; 3];
            for ch in 0..3 {
                let top = p00[ch] + (p10[ch] - p00[ch]) * fx;
                let bot = p01[ch] + (p11[ch] - p01[ch]) * fx;
                c[ch] = top + (bot - top) * fy;
            }
            out.push(c);
        }
    }
    Some(out)
}

/// W3C Filter Effects 标准 3-pass 可分离盒式高斯近似（Clamp-to-Edge 边界无黑边渗漏，O(W*H) 线性时间）。
fn gaussian_blur_rgb(src: &[[f32; 3]], w: usize, h: usize, sigma: f32) -> Vec<[f32; 3]> {
    let boxes = boxes_for_gauss(sigma, 3);
    let mut a = src.to_vec();
    let mut b = vec![[0.0f32; 3]; w * h];
    for &diameter in &boxes {
        let r = diameter / 2;
        if r == 0 {
            continue;
        }
        box_blur_h(&a, &mut b, w, h, r);
        box_blur_v(&b, &mut a, w, h, r);
    }
    a
}

fn boxes_for_gauss(sigma: f32, n: usize) -> [usize; 3] {
    let nf = n as f32;
    let w_ideal = ((12.0 * sigma * sigma / nf) + 1.0).sqrt();
    let mut wl = w_ideal.floor() as usize;
    if wl.is_multiple_of(2) {
        wl = wl.saturating_sub(1);
    }
    wl = wl.max(1);
    let wu = wl + 2;
    let m_ideal = (12.0 * sigma * sigma
        - nf * (wl * wl) as f32
        - 4.0 * nf * wl as f32
        - 3.0 * nf)
        / (-4.0 * wl as f32 - 4.0);
    let m = m_ideal.round().clamp(0.0, nf) as usize;
    std::array::from_fn(|i| if i < m { wl } else { wu })
}

fn box_blur_h(src: &[[f32; 3]], dst: &mut [[f32; 3]], w: usize, h: usize, r: usize) {
    let inv = 1.0 / (r + r + 1) as f32;
    for y in 0..h {
        let row = y * w;
        let first = src[row];
        let last = src[row + w - 1];
        let mut acc = [
            first[0] * (r + 1) as f32,
            first[1] * (r + 1) as f32,
            first[2] * (r + 1) as f32,
        ];
        for j in 1..=r {
            let p = src[row + j.min(w - 1)];
            acc[0] += p[0];
            acc[1] += p[1];
            acc[2] += p[2];
        }
        for x in 0..w {
            dst[row + x] = [acc[0] * inv, acc[1] * inv, acc[2] * inv];
            let add_idx = x + r + 1;
            let add_p = if add_idx < w { src[row + add_idx] } else { last };
            let sub_p = if x >= r { src[row + x - r] } else { first };
            acc[0] += add_p[0] - sub_p[0];
            acc[1] += add_p[1] - sub_p[1];
            acc[2] += add_p[2] - sub_p[2];
        }
    }
}

fn box_blur_v(src: &[[f32; 3]], dst: &mut [[f32; 3]], w: usize, h: usize, r: usize) {
    let inv = 1.0 / (r + r + 1) as f32;
    for x in 0..w {
        let first = src[x];
        let last = src[(h - 1) * w + x];
        let mut acc = [
            first[0] * (r + 1) as f32,
            first[1] * (r + 1) as f32,
            first[2] * (r + 1) as f32,
        ];
        for j in 1..=r {
            let p = src[j.min(h - 1) * w + x];
            acc[0] += p[0];
            acc[1] += p[1];
            acc[2] += p[2];
        }
        for y in 0..h {
            dst[y * w + x] = [acc[0] * inv, acc[1] * inv, acc[2] * inv];
            let add_idx = y + r + 1;
            let add_p = if add_idx < h {
                src[add_idx * w + x]
            } else {
                last
            };
            let sub_p = if y >= r { src[(y - r) * w + x] } else { first };
            acc[0] += add_p[0] - sub_p[0];
            acc[1] += add_p[1] - sub_p[1];
            acc[2] += add_p[2] - sub_p[2];
        }
    }
}

/// W3C Filter Effects `<feColorMatrix type="saturate">` 标准矩阵，输出预乘 BGRA8。
// 仅在壁纸工作线程烘焙。液态玻璃分别校正明暗两档，黑曜只需要深色一档。
fn bake_variants(base:&[[f32;3]],w:u32,h:u32,scale:f32)->[Vec<u8>;7] {
    let blur=|sigma:f32| gaussian_blur_rgb(base,w as usize,h as usize,(sigma*scale).max(0.6));
    let liquid_dark=filtered_bgra(&blur(5.),1.85,1.06,-7.65);
    let liquid_light=filtered_bgra(&blur(4.),1.95,1.04,0.);
    let pair=|sigma,dark,light| {
        let image=blur(sigma);
        (saturate_to_bgra(&image,dark),saturate_to_bgra(&image,light))
    };
    let glass=pair(18.,1.75,1.82);
    let mica=pair(40.,1.20,1.25);
    let obsidian=saturate_to_bgra(&blur(24.),1.40);
    [liquid_dark,liquid_light,glass.0,glass.1,mica.0,mica.1,obsidian]
}

#[cfg(test)]
pub(crate) fn test_background(rgb:&[[f32;3]],w:u32,h:u32, generation:u64)->MonitorScope {
    monitor::test_scope(Arc::new(BakedWallpaper {
        width:w,height:h,generation,variants:bake_variants(rgb,w,h,1.0),
    }))
}

fn saturate_to_bgra(rgb: &[[f32; 3]], sat: f32) -> Vec<u8> {
    filtered_bgra(rgb,sat,1.,0.)
}

fn filtered_bgra(rgb:&[[f32;3]],sat:f32,gain:f32,bias:f32)->Vec<u8> {
    let mut out = Vec::with_capacity(rgb.len() * 4);
    for &[r, g, b] in rgb {
        let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let sr = ((luma + (r - luma) * sat) * gain + bias).round().clamp(0.0, 255.0) as u8;
        let sg = ((luma + (g - luma) * sat) * gain + bias).round().clamp(0.0, 255.0) as u8;
        let sb = ((luma + (b - luma) * sat) * gain + bias).round().clamp(0.0, 255.0) as u8;
        out.extend_from_slice(&[sb, sg, sr, 255]);
    }
    out
}

impl<'a> Canvas<'a> {
    pub(crate) fn wallpaper_bitmap(
        &self,
        baked: &BakedWallpaper,
        variant: usize,
    ) -> windows::core::Result<ID2D1Bitmap1> {
        let mut cache = self.device_wallpaper_cache().borrow_mut();
        let needs_reset = cache
            .as_ref()
            .is_none_or(|c| c.generation != baked.generation);
        if needs_reset {
            *cache = Some(DeviceWallpaperCache {
                generation: baked.generation,
                bitmaps: Default::default(),
            });
        }
        let slot = &mut cache.as_mut().unwrap().bitmaps[variant];
        if let Some(bmp) = slot {
            return Ok(bmp.clone());
        }
        let bmp = self.bitmap(
            D2D_SIZE_U {
                width: baked.width,
                height: baked.height,
            },
            &baked.variants[variant],
        )?;
        *slot = Some(bmp.clone());
        Ok(bmp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gaussian_blur_preserves_uniform_color_and_saturate_boosts_chroma() {
        let w = 64usize;
        let h = 36usize;
        let uniform = vec![[120.0, 160.0, 210.0]; w * h];
        let blurred = gaussian_blur_rgb(&uniform, w, h, 8.0);
        for px in &blurred {
            assert!((px[0] - 120.0).abs() < 0.5);
            assert!((px[1] - 160.0).abs() < 0.5);
            assert!((px[2] - 210.0).abs() < 0.5);
        }
        let bgra_base = saturate_to_bgra(&blurred[..1], 1.0);
        let bgra_boost = saturate_to_bgra(&blurred[..1], 1.65);
        // 蓝色分量高于亮度均值，提饱和后 B (index 0) 增大、R (index 2) 减小。
        assert!(bgra_boost[0] > bgra_base[0]);
        assert!(bgra_boost[2] < bgra_base[2]);
    }
}

#[test]
fn widget_wallpaper_uses_local_region(){
 let mut pixels=vec![0;100*40*4];
 for row in pixels.as_chunks_mut::<400>().0{row[200..].fill(255);}
 let image=BakedWallpaper{width:100,height:40,generation:1,variants:[pixels,vec![],vec![],vec![],vec![],vec![],vec![]]};
 let mut vp=WallpaperViewport{monitor_size:[1000.,400.],card_origin:[10.,10.],card_scale:1.};
 let dark = sample_local_from_baked(&image,vp,[300.,180.]);
 assert!(!dark.is_light && dark.tint_rgb == [0, 0, 0]);
 assert!(dark.luma_spread < 1e-4 && dark.edge_complexity < 1e-4 && dark.clutter_score < 1e-4);
 vp.card_origin[0]=600.;
 let bright = sample_local_from_baked(&image,vp,[300.,180.]);
 assert!(bright.is_light && bright.tint_rgb == [255, 255, 255]);
 assert!(bright.luma_spread < 1e-4 && bright.edge_complexity < 1e-4 && bright.clutter_score < 1e-4);
}

#[test]
fn widget_wallpaper_detects_bimodal_and_high_frequency_clutter() {
    let w = 90usize;
    let h = 90usize;
    // 1. 高频棋盘格纹理（模拟暗红树叶 + 亮蓝天交错）
    let mut checker = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let idx = (y * w + x) * 4;
            let cell = ((x / 10) + (y / 10)) % 2;
            let (b, g, r) = if cell == 0 { (24, 18, 52) } else { (235, 224, 198) };
            checker[idx..idx + 4].copy_from_slice(&[b, g, r, 255]);
        }
    }
    let checker_img = BakedWallpaper {
        width: w as u32,
        height: h as u32,
        generation: 1,
        variants: [checker, vec![], vec![], vec![], vec![], vec![], vec![]],
    };
    let vp = WallpaperViewport {
        monitor_size: [900.0, 900.0],
        card_origin: [0.0, 0.0],
        card_scale: 1.0,
    };
    let cs = sample_local_from_baked(&checker_img, vp, [900.0, 900.0]);
    assert!(cs.luma_spread > 0.65, "spread={}", cs.luma_spread);
    assert!(cs.edge_complexity > 0.50, "edge={}", cs.edge_complexity);
    assert!(cs.clutter_score > 0.75, "clutter={}", cs.clutter_score);

    // 2. 低频双峰分界（左半全暗 / 右半全亮）
    let mut split = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let idx = (y * w + x) * 4;
            let v = if x < w / 2 { 10 } else { 248 };
            split[idx..idx + 4].copy_from_slice(&[v, v, v, 255]);
        }
    }
    let split_img = BakedWallpaper {
        width: w as u32,
        height: h as u32,
        generation: 2,
        variants: [split, vec![], vec![], vec![], vec![], vec![], vec![]],
    };
    let sp = sample_local_from_baked(&split_img, vp, [900.0, 900.0]);
    assert!(sp.luma_p10 < 0.05, "p10={}", sp.luma_p10);
    assert!(sp.luma_p90 > 0.90, "p90={}", sp.luma_p90);
    assert!(sp.luma_spread > 0.85, "spread={}", sp.luma_spread);
    assert!(sp.edge_complexity < cs.edge_complexity);
    assert!(sp.clutter_score > 0.75, "clutter={}", sp.clutter_score);
}
