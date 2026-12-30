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
pub mod motion;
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
    /// P5A 当前帧是否允许运行持续动效（由 `motion::MotionPolicy` 计算，默认 `false`）。
    pub motion_allowed: bool,
}

impl Default for WidgetFrameState {
    fn default() -> Self {
        Self {
            hover: 0.0,
            wallpaper: None,
            pointer_local: None,
            glass_intensity: 65,
            live_wallpaper: false,
            motion_allowed: false,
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

/// P5B 10 号组件：专注计时器只读快照。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FocusWidgetSnapshot {
    pub task: String,
    pub total_seconds: u32,
    pub remaining_seconds: u32,
    pub running: bool,
    pub is_break: bool,
}

/// P5B 12 号组件：照片相框只读快照（仅携带用户选定范围内的元数据）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PhotoWidgetSnapshot {
    pub title: String,
    pub caption: String,
    pub exif: String,
    pub index: usize,
    pub total: usize,
}

/// P5B 13 号组件：音量混音台单应用会话只读快照。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MixerSessionSnapshot {
    pub id: String,
    pub app_name: String,
    pub volume: f32,
    pub muted: bool,
}

/// P5B 14 号组件：AI 额度看板单个周期限额圆环行（严禁包含密钥或完整账号信息）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct AiQuotaRingRow {
    pub name: String,
    pub remaining_pct: u8,
    pub reset_hint: String,
    pub color_rgb: Option<[u8; 3]>,
}

/// P5B 14 号组件：AI 额度平台计费类型。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum AiQuotaPlatformKind {
    Rings {
        rows: Vec<AiQuotaRingRow>,
    },
    Balance {
        currency: String,
        symbol: String,
        total: String,
        gift: String,
        topup: String,
        low_warning: bool,
    },
}

impl Default for AiQuotaPlatformKind {
    fn default() -> Self {
        Self::Rings { rows: Vec::new() }
    }
}

/// P5B 14 号组件：单个 AI 平台额度快照（严禁包含密钥或完整账号信息）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct AiQuotaPlatformSnapshot {
    pub label: String,
    pub status: String,
    pub kind: AiQuotaPlatformKind,
}

/// P5B 14 号组件：AI 额度看板只读快照（多平台可扩展）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct AiQuotaWidgetSnapshot {
    pub platforms: Vec<AiQuotaPlatformSnapshot>,
    pub active_index: usize,
    pub overview_mode: bool,
}

/// P5B 15 号组件：单件快递追踪只读快照（单号须已脱敏，不含取件码）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ParcelItemSnapshot {
    pub carrier_short: String,
    pub carrier: String,
    pub item_title: String,
    pub masked_code: String,
    pub stage_label: String,
    pub progress_pct: u8,
    pub detail: String,
    pub eta_hint: String,
}

/// P5B 15 号组件：快递追踪只读快照（多平台多件包裹）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ParcelWidgetSnapshot {
    pub items: Vec<ParcelItemSnapshot>,
    pub active_index: usize,
    pub carrier_filter: String,
    pub list_mode: bool,
}

/// P5B 17 号组件：邮件摘要只读快照（默认不包含正文）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MailWidgetSnapshot {
    pub account_label: String,
    pub unread_count: u32,
    pub latest_subject: String,
    pub authorized: bool,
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
    pub focus: Option<&'a FocusWidgetSnapshot>,
    pub photo: Option<&'a PhotoWidgetSnapshot>,
    pub mixer_sessions: &'a [MixerSessionSnapshot],
    pub ai_quota: Option<&'a AiQuotaWidgetSnapshot>,
    pub parcel: Option<&'a ParcelWidgetSnapshot>,
    pub mail: Option<&'a MailWidgetSnapshot>,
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

/// 显式选择组件来源时不修改桌面共享的昼夜开关。空值和 follow 延续旧的组合规则。
pub fn base_light(mode: &str, apps: bool, legacy: Option<bool>, hour: u16) -> bool {
    match mode {
        "apps" | "wallpaper" => apps,
        "day-night" => (7..19).contains(&hour),
        "light" => true,
        "dark" => false,
        _ => legacy.unwrap_or(apps),
    }
}

/// 编辑器、运行时和独立歌词使用同一张按屏快照。固定单卡优先，黑曜材质始终深色。
pub fn widget_light(
    cfg: &DesktopWidgets,
    i: usize,
    fallback: bool,
    viewport: Option<WallpaperViewport>,
) -> bool {
    if i >= cfg.slot_count() {
        return fallback;
    }
    let card = cfg.card(i);
    let material = if card.material == "follow" {
        &cfg.material
    } else {
        &card.material
    };
    if material == "obsidian" {
        return false;
    }
    if let Some(light) = cfg.resolved_theme_mode(i) {
        return light;
    }
    let legacy = matches!(cfg.theme_mode.as_str(), "" | "follow") && cfg.adaptive_ink;
    if (cfg.theme_mode == "wallpaper" || legacy)
        && let Some(sample) =
            viewport.and_then(|v| crate::wallpaper::sample_local_wallpaper(v, cfg.base_size(i)))
    {
        return crate::surface::resolve_surface_theme(
            material,
            crate::surface::ThemePolarity::Auto,
            sample,
            62,
            None,
        )
        .is_light;
    }
    fallback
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
    let resolved_light = widget_light(cfg, kind, light, state.wallpaper);
    let enhanced = cfg.adaptive_ink;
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
            .clamp(if enhanced { 68 } else { 10 }, 100) as f32
            / 100.,
        hover: state.hover,
        wallpaper: state.wallpaper,
        pointer_local: state.pointer_local,
        glass_intensity: card.glass_intensity.unwrap_or(state.glass_intensity).min(100),
        adaptive_ink: false,
        live_wallpaper: state.live_wallpaper,
    };

    let theme = draw_glass_card(c, layout.outer, layout.outer_radius, resolved_light, surface)?;
    // 对比度只增强文字衬底与透明度下限，不再反向决定整张卡的明暗。
    let shadow = theme
        .text_backdrop
        .or_else(|| {
            enhanced.then_some(crate::surface::SurfaceTextBackdrop {
                rgb: if theme.is_light { [255; 3] } else { [0; 3] },
                opacity: 0.50,
                offset_y: 0.5,
                spread: 0.75,
                strong_drop_shadow: false,
            })
        })
        .map(TextShadow::from_backdrop);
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
    )
    .with_motion_allowed(state.motion_allowed);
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

#[cfg(test)]
mod desktop_theme_tests {
    use super::*;

    #[test]
    fn sources_preserve_legacy_and_fixed_cards() {
        assert!(!base_light("apps", false, Some(true), 12));
        assert!(base_light("", false, Some(true), 12));
        assert!(!base_light("day-night", true, None, 19));
        assert!(base_light("day-night", false, None, 7));
        let mut cfg = DesktopWidgets::default();
        cfg.theme_mode = "wallpaper".into();
        cfg.adaptive_ink = true;
        cfg.card_mut(0).theme_mode = Some("light".into());
        assert!(widget_light(&cfg, 0, false, None));
        cfg.card_mut(0).theme_mode = None;
        assert!(!widget_light(&cfg, 0, false, None));
        cfg.card_mut(0).material = "obsidian".into();
        assert!(!widget_light(&cfg, 0, true, None));
    }
}

#[cfg(test)]
mod p7_contact_sheet_tests {
    use super::*;
    use crate::offscreen::OffscreenSurface;
    use lumi_core::desktop_layout::{CountdownItem, Todo, WidgetSizeClass};
    use lumi_core::event::{MediaProgress, MediaSessionInfo, WeatherSnapshot, WirelessDevice};
    use std::path::PathBuf;

    fn blit_card(
        sheet: &mut [u8],
        sheet_w: usize,
        dst_x: usize,
        dst_y: usize,
        card: &[u8],
        card_w: usize,
        card_h: usize,
    ) {
        for y in 0..card_h {
            for x in 0..card_w {
                let si = (y * card_w + x) * 4;
                let di = ((dst_y + y) * sheet_w + (dst_x + x)) * 4;
                let sa = card[si + 3] as f32 / 255.0;
                if sa <= 0.0 {
                    continue;
                }
                let inv = 1.0 - sa;
                sheet[di] = (card[si] as f32 * sa + sheet[di] as f32 * inv).round() as u8;
                sheet[di + 1] =
                    (card[si + 1] as f32 * sa + sheet[di + 1] as f32 * inv).round() as u8;
                sheet[di + 2] =
                    (card[si + 2] as f32 * sa + sheet[di + 2] as f32 * inv).round() as u8;
                sheet[di + 3] = 255;
            }
        }
    }

    fn save_sheet_png(path: &PathBuf, rgba_buf: &[u8], w: u32, h: u32) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        let img = image::RgbaImage::from_raw(w, h, rgba_buf.to_vec()).unwrap();
        img.save(path).unwrap();
    }

    #[test]
    #[ignore = "需要 Direct3D 离屏绘制"]
    fn p7_render_all_18_widgets_contact_sheets() {
        let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("docs")
            .join("plans")
            .join("desktop-widgets")
            .join("p7-native");

        let card_w = 352usize;
        let card_h = 168usize;
        let pad = 24usize;
        let cols = 2usize;

        let now = SYSTEMTIME {
            wYear: 2026,
            wMonth: 12,
            wDay: 30,
            wDayOfWeek: 3,
            wHour: 9,
            wMinute: 59,
            wSecond: 42,
            ..Default::default()
        };
        let weather = WeatherSnapshot {
            city: "呼伦贝尔海拉尔区".into(),
            latitude: 49.21,
            longitude: 119.77,
            temp_c: -18.0,
            feels_like_c: f32::NAN,
            condition: "晴冷".into(),
            humidity: 48,
            wind_speed_kmh: 12.0,
            wind_direction_deg: 315.0,
            uv_index: 1.0,
            aqi: Some(28),
            pm2_5: Some(11.0),
            sunrise: "07:45".into(),
            sunset: "16:10".into(),
            updated_at: "09:50".into(),
            code: 0,
            is_night: false,
            slots: Vec::new(),
            daily: Vec::new(),
            error: None,
        };
        let media = MediaSessionInfo {
            title: "夜曲 · 超长曲目标题截断回归测试版本".into(),
            artist: "Lumi Studio".into(),
            album: "Midnight Glass".into(),
            is_playing: false,
            ..Default::default()
        };
        let progress = MediaProgress {
            position_seconds: 65.0,
            duration_seconds: 215.0,
            sampled_at: std::time::Instant::now(),
        };
        let devices = vec![
            WirelessDevice {
                id: "airpods".into(),
                name: "AirPods Pro 2".into(),
                kind: lumi_core::event::DeviceKind::Headset,
                transport: lumi_core::event::DeviceTransport::Bluetooth,
                online: true,
                battery: Some(lumi_core::event::BatteryReading {
                    percent: 82,
                    charging: Some(false),
                }),
                left: Some(lumi_core::event::BatteryReading {
                    percent: 85,
                    charging: Some(false),
                }),
                right: Some(lumi_core::event::BatteryReading {
                    percent: 74,
                    charging: Some(false),
                }),
                case: Some(lumi_core::event::BatteryReading {
                    percent: 90,
                    charging: Some(false),
                }),
            },
            WirelessDevice {
                id: "mx3s".into(),
                name: "MX Master 3S".into(),
                kind: lumi_core::event::DeviceKind::Mouse,
                transport: lumi_core::event::DeviceTransport::Bluetooth,
                online: true,
                battery: Some(lumi_core::event::BatteryReading {
                    percent: 18,
                    charging: Some(true),
                }),
                left: None,
                right: None,
                case: None,
            },
        ];
        let companion = CompanionWidgetInfo {
            persona: "微光".into(),
            status: "随时在呢".into(),
            message: "晚上好，今天的工作辛苦啦。".into(),
            hint: "点击继续对话".into(),
        };
        let focus = FocusWidgetSnapshot {
            task: "完成 P7 桌面组件综合回归验收".into(),
            total_seconds: 1500,
            remaining_seconds: 1458,
            running: true,
            is_break: false,
        };
        let photo = PhotoWidgetSnapshot {
            title: "湖畔晨光".into(),
            caption: "清晨 06:12 · 薄雾与微光".into(),
            exif: "35mm · f/1.8 · 1/1250s · ISO 100 · Sony A7IV".into(),
            index: 1,
            total: 12,
        };
        let mixer = vec![
            MixerSessionSnapshot {
                id: "edge".into(),
                app_name: "Microsoft Edge".into(),
                volume: 0.72,
                muted: false,
            },
            MixerSessionSnapshot {
                id: "teams".into(),
                app_name: "Teams 会议".into(),
                volume: 1.0,
                muted: false,
            },
            MixerSessionSnapshot {
                id: "music".into(),
                app_name: "Lumi Music".into(),
                volume: 0.38,
                muted: true,
            },
        ];
        let ai_quota = AiQuotaWidgetSnapshot {
            platforms: vec![
                AiQuotaPlatformSnapshot {
                    label: "Gemini".into(),
                    status: "warning".into(),
                    kind: AiQuotaPlatformKind::Rings {
                        rows: vec![AiQuotaRingRow {
                            name: "Gemini 5 小时".into(),
                            remaining_pct: 6,
                            reset_hint: "04:00 重置".into(),
                            color_rgb: None,
                        }],
                    },
                },
                AiQuotaPlatformSnapshot {
                    label: "DeepSeek".into(),
                    status: "ok".into(),
                    kind: AiQuotaPlatformKind::Balance {
                        currency: "CNY".into(),
                        symbol: "¥".into(),
                        total: "9.16".into(),
                        gift: "0.00".into(),
                        topup: "9.16".into(),
                        low_warning: false,
                    },
                },
            ],
            active_index: 0,
            overview_mode: false,
        };
        let parcel = ParcelWidgetSnapshot {
            items: vec![
                ParcelItemSnapshot {
                    carrier_short: "顺丰".into(),
                    carrier: "顺丰速运".into(),
                    item_title: "机械键盘 PBT 键帽套装".into(),
                    masked_code: "SF1234567890123".into(),
                    stage_label: "派送中".into(),
                    progress_pct: 82,
                    detail: "杭州西湖网点派送中".into(),
                    eta_hint: "今日 18:00 前".into(),
                },
                ParcelItemSnapshot {
                    carrier_short: "顺丰".into(),
                    carrier: "顺丰速运".into(),
                    item_title: "Mac mini M4 Pro 编织电源线".into(),
                    masked_code: "SF****9102".into(),
                    stage_label: "干线中".into(),
                    progress_pct: 45,
                    detail: "上海虹桥转运中心发出".into(),
                    eta_hint: "明日 10:00 前".into(),
                },
            ],
            active_index: 0,
            carrier_filter: "all".into(),
            list_mode: false,
        };
        let mail = MailWidgetSnapshot {
            account_label: "工作邮箱".into(),
            unread_count: 128,
            latest_subject: "关于 Q1 桌面体验评审会议纪要与后续排期确认".into(),
            authorized: true,
        };
        let cpu_hist = [18.0, 24.0, 31.0, 42.0, 37.0, 55.0, 48.0, 41.0];
        let mem_hist = [62.0, 62.0, 63.0, 64.0, 64.0, 65.0, 66.0, 66.0];

        let mut cfg = DesktopWidgets {
            clock_show_seconds: true,
            clock_show_date: true,
            countdown_items: vec![CountdownItem {
                title: "年度发布日里程碑".into(),
                target_date: "2030-07-04".into(),
            }],
            countdown_active_index: 0,
            todos: vec![
                Todo {
                    text: "核对多屏 DPI 与明暗跟随规则".into(),
                    done: false,
                    ..Default::default()
                },
                Todo {
                    text: "完成 18 类组件原生截图自检".into(),
                    done: true,
                    ..Default::default()
                },
            ],
            note_text: "灵感记录\n1. 先精修默认体验，再开放自由创作。\n2. 动效默认关闭并遵循系统减少动画。".into(),
            photo_dir: r"C:\Pictures\Lakes".into(),
            water_ml: 1250,
            water_goal_ml: 2000,
            water_date: "2026-12-30".into(),
            focus_minutes: 25,
            focus_task: "完成 P7 综合验收".into(),
            material: "solid".into(),
            ..Default::default()
        };
        cfg.cards[0].style_variant = Some("digital".into());
        cfg.cards[1].style_variant = Some("disc".into());
        cfg.cards[2].style_variant = Some("sparkline".into());
        cfg.cards[3].style_variant = Some("ticket_stamp".into());
        cfg.cards[4].style_variant = Some("week_strip".into());
        cfg.cards[5].style_variant = Some("dual_metric".into());
        cfg.cards[6].style_variant = Some("lowest_bar".into());
        cfg.cards[7].style_variant = Some("progress_ring".into());
        cfg.cards[9].style_variant = Some("split".into());
        cfg.cards[10].style_variant = Some("flip".into());
        cfg.cards[11].style_variant = Some("paper".into());
        cfg.cards[12].style_variant = Some("polaroid".into());
        for kind in 0..lumi_core::desktop_layout::COUNT {
            cfg.cards[kind].size_class = Some(WidgetSizeClass::Medium);
        }

        let data = Data {
            media: Some(&media),
            media_progress: Some(progress),
            cpu: 41.0,
            mem: 66.0,
            gpu: Some(29.0),
            cpu_history: &cpu_hist,
            mem_history: &mem_hist,
            weather: Some(&weather),
            devices: &devices,
            companion: Some(&companion),
            focus: Some(&focus),
            photo: Some(&photo),
            mixer_sessions: &mixer,
            ai_quota: Some(&ai_quota),
            parcel: Some(&parcel),
            mail: Some(&mail),
            now: Some(now),
            ..Default::default()
        };

        let surface = OffscreenSurface::new(card_w as u32, card_h as u32).unwrap();
        let groups: &[(&str, &[usize])] = &[
            ("core", &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9]),
            ("extended", &[10, 11, 12, 13, 14, 15, 16, 17]),
        ];

        for (group_name, kinds) in groups {
            let rows = kinds.len().div_ceil(cols);
            let sheet_w = cols * card_w + (cols + 1) * pad;
            let sheet_h = rows * card_h + (rows + 1) * pad;
            for light in [true, false] {
                let bg = if light {
                    [236u8, 240, 246, 255]
                } else {
                    [18u8, 22, 32, 255]
                };
                let mut sheet = vec![0u8; sheet_w * sheet_h * 4];
                for px in sheet.chunks_exact_mut(4) {
                    px.copy_from_slice(&bg);
                }
                for (idx, &kind) in kinds.iter().enumerate() {
                    let mut card_buf = vec![0u8; card_w * card_h * 4];
                    surface
                        .draw_rgba(96, &mut card_buf, |canvas| {
                            draw(canvas, &cfg, kind, light, &data)
                        })
                        .unwrap();
                    assert!(
                        card_buf.chunks_exact(4).any(|p| p[3] > 0),
                        "widget {kind} rendered empty in light={light}"
                    );
                    let r = idx / cols;
                    let c = idx % cols;
                    blit_card(
                        &mut sheet,
                        sheet_w,
                        pad + c * (card_w + pad),
                        pad + r * (card_h + pad),
                        &card_buf,
                        card_w,
                        card_h,
                    );
                }
                let tone = if light { "light" } else { "dark" };
                let path = out_dir.join(format!("{group_name}-{tone}.png"));
                save_sheet_png(&path, &sheet, sheet_w as u32, sheet_h as u32);
            }
        }
    }
}
