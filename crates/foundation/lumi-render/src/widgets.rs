//! 桌面和独立编辑面板共享原生绘图，预览不启动第二套数据采集。

use crate::{
    canvas::{Canvas, TextShadow},
    wallpaper::WallpaperViewport,
};

mod cache;
pub(crate) use cache::CardCache;
pub mod cards;
pub mod icons;
pub mod layout;
mod material;
mod panels;
pub mod primitives;

use lumi_core::{
    config::DesktopWidgets,
    event::{MediaProgress, MediaSessionInfo, WeatherSnapshot, WirelessDevice},
};

pub use icons::{VectorIcon, draw_vector_icon};
pub use layout::{CardLayoutMetrics, compute_card_layout};
pub use material::{draw_surface, draw_surface_with_wallpaper};
pub use primitives::{
    ActionHit, WidgetDrawCtx, draw_arc_gauge, draw_linear_meter, draw_smart_text, draw_sparkline,
    draw_sub_card, draw_sub_card_alpha, draw_vinyl_artwork, draw_vinyl_artwork_bitmap,
};

use windows::Win32::{
    Foundation::SYSTEMTIME,
    Graphics::Direct2D::{
        Common::{D2D_RECT_F, D2D1_COLOR_F},
        D2D1_ROUNDED_RECT,
    },
    System::SystemInformation::GetLocalTime,
};

/// 单张组件在当前帧的交互与壁纸折射状态。
#[derive(Clone, Copy, Debug)]
pub struct WidgetFrameState {
    /// 鼠标悬停弹簧过渡值（`0.0..=1.0`，弹簧过冲时内部自动钳制颜色/透明度插值）。
    pub hover: f32,
    /// 当前卡片在显示器完整屏幕坐标系下的壁纸折射采样视口。
    pub wallpaper: Option<WallpaperViewport>,
    /// 悬停时指针在当前卡片局部坐标系中的位置（仅 `hover > 0.01` 时触发镜面微光，静止 0 FPS）。
    pub pointer_local: Option<[f32; 2]>,
    /// 液态玻璃/亚克力通透度调节（`0..=100`，默认 `65`）。
    pub glass_intensity: u32,
    /// 当前桌面是否挂载了动态壁纸（如 Wallpaper Engine），无法采样静态像素时启用保守双峰磨砂兜底。
    pub live_wallpaper: bool,
}

impl Default for WidgetFrameState {
    fn default() -> Self {
        Self {
            hover: 0.0,
            wallpaper: None,
            pointer_local: None,
            glass_intensity: 65,
            live_wallpaper: false,
        }
    }
}

#[derive(Clone, Copy)]
struct Surface<'a> {
    material: &'a str,
    alpha: f32,
    hover: f32,
    wallpaper: Option<WallpaperViewport>,
    pointer_local: Option<[f32; 2]>,
    glass_intensity: u32,
    adaptive_ink: bool,
    live_wallpaper: bool,
}

pub fn rgba(rgb: [u8; 3], a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: f32::from(rgb[0]) / 255.0,
        g: f32::from(rgb[1]) / 255.0,
        b: f32::from(rgb[2]) / 255.0,
        a,
    }
}

fn draw_glass_card(
    canvas: &Canvas,
    bounds: D2D_RECT_F,
    radius: f32,
    light: bool,
    refraction: Surface,
) -> windows::core::Result<crate::surface::SurfaceTheme> {
    material::draw_surface_ex(
        canvas,
        bounds,
        radius,
        light,
        refraction.material,
        refraction.alpha,
        1.0,
        refraction.hover,
        refraction.wallpaper,
        refraction.glass_intensity,
        refraction.pointer_local,
        false,
        refraction.adaptive_ink,
        refraction.live_wallpaper,
    )
}

pub fn days_until(date_str: &str) -> Option<i64> {
    let mut parts = date_str.trim().split('-');
    let y: i32 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    if !(1..=9999).contains(&y)
        || parts.next().is_some()
        || !(1..=12).contains(&m)
        || !(1..=31).contains(&d)
    {
        return None;
    }
    let now = unsafe { GetLocalTime() };
    let target = civil_to_days(y, m, d);
    let next = if m == 12 {
        civil_to_days(y + 1, 1, 1)
    } else {
        civil_to_days(y, m + 1, 1)
    };
    if target >= next {
        return None;
    }
    let today = civil_to_days(
        i32::from(now.wYear),
        u32::from(now.wMonth),
        u32::from(now.wDay),
    );
    Some(target - today)
}

pub fn civil_to_days(y: i32, m: u32, d: u32) -> i64 {
    let y = i64::from(y) - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = i64::from(m) + if m > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// 农历与节气辅助文案（供时钟与日历卡片直接复用）。
pub fn lunar_footer_text(year: i32, month: u32, day: u32) -> String {
    panels::lunar_footer_text(year, month, day)
}

/// 近期节日倒计时徽章文案（供时钟与日历卡片直接复用）。
pub fn upcoming_festival_badge(year: i32, month: u32, day: u32) -> String {
    panels::upcoming_festival_badge(year, month, day)
}

/// 本机 CPU 简称（仅首次从注册表读取并缓存，供硬件监控卡片复用）。
pub fn short_cpu_label() -> &'static str {
    panels::short_cpu_label()
}

/// 本机硬件底部摘要文案（CPU 简称 + 实时内存占用 GB，供硬件监控卡片复用）。
pub fn hardware_footer_meta(cpu: f32, mem: f32) -> (String, String) {
    panels::hardware_footer_meta(cpu, mem)
}

/// 桌面陪伴聊天卡片的轻量只读展示快照（不接触 DPAPI 密文原文，只展示当前人格与公开状态/最近寄语）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CompanionWidgetInfo {
    pub persona: String,
    pub status: String,
    pub message: String,
    pub hint: String,
}

/// 只引用宿主已经采集的快照。编辑面板无实时源时明确显示空态。
#[derive(Default)]
pub struct Data<'a> {
    pub media: Option<&'a MediaSessionInfo>,
    pub media_progress: Option<MediaProgress>,
    pub media_spin_rad: f32,
    pub spectrum: [f32; 8],
    pub cpu: f32,
    pub mem: f32,
    pub gpu: Option<f32>,
    pub cpu_history: &'a [f32],
    pub mem_history: &'a [f32],
    pub calendar_month_offset: i32,
    pub weather: Option<&'a WeatherSnapshot>,
    pub devices: &'a [WirelessDevice],
    pub companion: Option<&'a CompanionWidgetInfo>,
    pub now: Option<SYSTEMTIME>,
}

impl Data<'_> {
    /// 获取本次渲染使用的本地时间（测试可通过 `now` 注入确定性时间）。
    pub fn local_time(&self) -> SYSTEMTIME {
        self.now.unwrap_or_else(|| unsafe { GetLocalTime() })
    }
}

/// 背景窗只裁剪到卡片内部。
pub fn blur_regions(cfg: &DesktopWidgets, i: usize, mut add: impl FnMut(D2D1_ROUNDED_RECT)) {
    let projected = cfg.projected(i);
    let kind = cfg.kind(i);
    let cfg = &*projected;
    let size_class = cfg.effective_size_class(kind);
    let [w, h] = size_class.base_dimensions();
    let r = layout::card_outer_radius(size_class, w, h);
    add(D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: w,
            bottom: h,
        },
        radiusX: r,
        radiusY: r,
    });
}

/// 默认无悬停/无壁纸视口的绘制入口（兼容离屏单元测试）。
pub fn draw(
    c: &Canvas,
    cfg: &DesktopWidgets,
    i: usize,
    light: bool,
    data: &Data,
) -> windows::core::Result<()> {
    draw_with_state(c, cfg, i, light, data, WidgetFrameState::default())
}

/// 在组件本地原点绘制，支持静默环境态 `saturate(0.76) brightness(0.94)` 连续唤醒、壁纸折射及无界双层柔光文字投影。
pub fn draw_with_state(
    c: &Canvas,
    cfg: &DesktopWidgets,
    i: usize,
    light: bool,
    data: &Data,
    state: WidgetFrameState,
) -> windows::core::Result<()> {
    draw_with_state_and_actions(c, cfg, i, light, data, state).map(|_| ())
}

/// 在组件本地原点绘制并返回卡片内部全部 `ActionHit` 按钮热区（命中 `CardCache` 时同样返回缓存的 `ActionHit`）。
pub fn draw_with_state_and_actions(
    c: &Canvas,
    cfg: &DesktopWidgets,
    i: usize,
    light: bool,
    data: &Data,
    state: WidgetFrameState,
) -> windows::core::Result<Vec<ActionHit>> {
    if let Some(actions) = cache::replay(c, cfg, i, light, data, state) {
        return Ok(actions);
    }
    draw_uncached(c, cfg, i, light, data, state)
}

fn draw_uncached(
    c: &Canvas,
    cfg: &DesktopWidgets,
    i: usize,
    light: bool,
    data: &Data,
    state: WidgetFrameState,
) -> windows::core::Result<Vec<ActionHit>> {
    let projected = cfg.projected(i);
    let kind = cfg.kind(i);
    let cfg = &*projected;
    let card = &cfg.cards[kind];
    let mat = if card.material == "follow" {
        &cfg.material
    } else {
        &card.material
    };
    let amb = if cfg.effective_ambient(kind) {
        1.0 - state.hover.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let sat = 1.0 - 0.24 * amb;
    let bri = 1.0 - 0.06 * amb;
    c.with_color_filter(sat, bri, || draw_card(c, cfg, kind, light, data, mat, state))
}

fn draw_card(
    c: &Canvas,
    cfg: &DesktopWidgets,
    kind: usize,
    light: bool,
    data: &Data,
    mat: &str,
    state: WidgetFrameState,
) -> windows::core::Result<Vec<ActionHit>> {
    let size_class = cfg.effective_size_class(kind);
    let style_variant = cfg.effective_style_variant(kind);
    let [w, h] = size_class.base_dimensions();
    let card = &cfg.cards[kind];
    let layout = layout::compute_card_layout(size_class, w, h);
    let (resolved_light, resolved_adaptive) = match cfg.resolved_theme_mode(kind) {
        Some(true) => (true, false),
        Some(false) => (false, false),
        None => (light, cfg.adaptive_ink),
    };
    // 9 号独立桌面歌词组件选择 `borderless` 构型时强制使用无界透明表面，其余构型继续跟随物理材质
    let surface_material = if kind == lumi_core::desktop_layout::LYRICS_WIDGET_INDEX
        && style_variant == "borderless"
    {
        "borderless"
    } else {
        mat
    };
    let surface = Surface {
        material: surface_material,
        alpha: card
            .opacity
            .clamp(if resolved_adaptive { 68 } else { 10 }, 100) as f32
            / 100.,
        hover: state.hover,
        wallpaper: state.wallpaper,
        pointer_local: state.pointer_local,
        glass_intensity: card.glass_intensity.unwrap_or(state.glass_intensity).min(100),
        adaptive_ink: resolved_adaptive,
        live_wallpaper: state.live_wallpaper,
    };

    let theme = draw_glass_card(c, layout.outer, layout.outer_radius, resolved_light, surface)?;
    let shadow = theme.text_backdrop.map(TextShadow::from_backdrop);
    let ctx = WidgetDrawCtx::new(
        c,
        theme,
        size_class,
        style_variant,
        w,
        h,
        layout.outer_radius,
        layout,
        theme.is_light,
        state.hover,
        state.pointer_local,
    );
    c.with_text_shadow(shadow, || cards::draw(kind, &ctx, cfg, data))?;
    Ok(ctx.take_actions())
}

#[cfg(test)]
mod clock_tests {
    use super::*;
    use crate::offscreen::OffscreenSurface;

    #[test]
    #[ignore = "需要 Direct3D 离屏绘制"]
    fn native_materials_render_all_cards() {
        let surface = OffscreenSurface::new(520, 360).unwrap();
        let mut pixels = vec![0; 520 * 360 * 4];
        let hist = [24.0, 28.0, 31.0, 35.0, 38.0];
        let data = Data {
            cpu: 38.,
            mem: 64.,
            cpu_history: &hist,
            mem_history: &hist,
            ..Default::default()
        };
        for light in [false, true] {
            let mut samples = Vec::new();
            for key in [
                "liquid_glass",
                "acrylic",
                "mica",
                "metal",
                "paper",
                "obsidian",
                "borderless",
            ] {
                let cfg = DesktopWidgets {
                    material: key.into(),
                    ..Default::default()
                };
                for i in 0..lumi_core::desktop_layout::COUNT {
                    let [w, h] = cfg.base_size(i);
                    assert!(w <= 520. && h <= 360.);
                    surface
                        .draw_rgba(96, &mut pixels, |c| draw(c, &cfg, i, light, &data))
                        .unwrap();
                    assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[3] != 0), "{i}: {key}");
                    if i == 2 {
                        // 取顶栏与仪表之间的卡片底面采样点 (x=240, y=42)
                        let at = (520 * 42 + 240) * 4;
                        samples.push(pixels[at..at + 4].to_vec());
                        assert_eq!(pixels[at + 3] == 0, key == "borderless");
                    }
                }
            }
            samples.sort();
            samples.dedup();
            assert_eq!(samples.len(), 7);
        }
    }

    #[test]
    #[ignore = "需要 Direct3D 离屏绘制"]
    fn ambient_state_desaturates_hides_badge_and_recovers_on_hover() {
        let surface = OffscreenSurface::new(520, 360).unwrap();
        let hist = [35.0, 40.0, 45.0];
        let data = Data {
            cpu: 45.,
            mem: 62.,
            cpu_history: &hist,
            mem_history: &hist,
            ..Default::default()
        };
        let cfg = DesktopWidgets {
            material: "paper".into(),
            ambient: true,
            ..Default::default()
        };
        let mut resting = vec![0; 520 * 360 * 4];
        let mut hovered = vec![0; 520 * 360 * 4];
        surface
            .draw_rgba(96, &mut resting, |c| {
                draw_with_state(
                    c,
                    &cfg,
                    2,
                    false,
                    &data,
                    WidgetFrameState {
                        hover: 0.0,
                        wallpaper: None,
                        ..Default::default()
                    },
                )
            })
            .unwrap();
        surface
            .draw_rgba(96, &mut hovered, |c| {
                draw_with_state(
                    c,
                    &cfg,
                    2,
                    false,
                    &data,
                    WidgetFrameState {
                        hover: 1.0,
                        wallpaper: None,
                        ..Default::default()
                    },
                )
            })
            .unwrap();
        assert_ne!(resting, hovered);
    }

    #[test]
    #[ignore = "需要 Direct3D 离屏绘制"]
    fn clock_rollover_and_resume_clear_previous_pixels() {
        let surface = OffscreenSurface::new(520, 260).unwrap();
        let before = SYSTEMTIME {
            wYear: 2026,
            wMonth: 12,
            wDay: 31,
            wDayOfWeek: 4,
            wHour: 23,
            wMinute: 59,
            wSecond: 59,
            ..Default::default()
        };
        let midnight = SYSTEMTIME {
            wYear: 2027,
            wMonth: 1,
            wDay: 1,
            wDayOfWeek: 5,
            ..Default::default()
        };
        for style in ["minimal_typo", "flip_card", "glass_pill", "modern", "serif"] {
            for light in [false, true] {
                for seconds in [false, true] {
                    let cfg = DesktopWidgets {
                        clock_style: style.into(),
                        clock_show_seconds: seconds,
                        clock_show_date: true,
                        ..Default::default()
                    };
                    let render = |time| {
                        let mut pixels = vec![0; 520 * 260 * 4];
                        let data = Data {
                            now: Some(time),
                            ..Default::default()
                        };
                        surface
                            .draw_rgba(96, &mut pixels, |canvas| {
                                draw(canvas, &cfg, 0, light, &data)
                            })
                            .unwrap();
                        assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[3] > 0));
                        pixels
                    };
                    let initial = render(before);
                    let next = render(midnight);
                    assert!(initial != next);
                    assert!(
                        next != render(SYSTEMTIME {
                            wDay: 2,
                            wDayOfWeek: 6,
                            ..midnight
                        })
                    );
                    if style != "flip_card" {
                        assert_eq!(
                            seconds,
                            next != render(SYSTEMTIME {
                                wSecond: 1,
                                ..midnight
                            })
                        );
                    }
                    assert!(
                        next != render(SYSTEMTIME {
                            wHour: 8,
                            ..midnight
                        })
                    );
                    assert!(initial == render(before));
                }
            }
        }
    }
}
