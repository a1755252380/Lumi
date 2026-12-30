use std::{borrow::Cow, sync::OnceLock, time::Instant};

mod navigation;
mod primitives;
mod slot_surfaces;

pub use primitives::LayoutTier;

use lumi_audio::AudioEndpoint;
use lumi_core::{
    config::Island,
    event::{AudioFlow, BatteryReading, DeviceKind, DeviceTransport, QuotaSnapshot, QuotaStatus},
};
use lumi_render::canvas::Canvas;
use windows::{
    Win32::{
        Foundation::RECT,
        Graphics::Direct2D::{
            Common::{D2D_POINT_2F, D2D_RECT_F, D2D1_COLOR_F, D2D1_GRADIENT_STOP},
            D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES,
            D2D1_ROUNDED_RECT,
        },
    },
    core::Result,
};

use crate::{
    DockEdge, IslandMode, IslandPage, IslandState, MailFilter,
    state::{EXPANDED_NOTCH_EAR, IDLE_SIZE, IslandToast, MONITOR_PAGE_SIZE, NOTCH_EAR, PEEK_SIZE, PanelDetail, SIDE_BADGE_GAP, SIDE_BADGE_SIZE, SIDE_BADGE_STEP},
};

#[derive(Debug, Clone, PartialEq)]
pub enum IslandHit {
    ToggleExpand,
    DragHandle,
    OpenSettings,
    OpenChat,
    OpenSalarySettings,
    SalaryCoinRain,
    DashboardRing { index: usize, opens_quota: bool },
    OpenPage(IslandPage),
    PanelPage(usize),
    PokeRobot,
    OpenPlayer,
    ToggleOutputMute,
    SetOutputVolume { fraction: f32 },
    TogglePanelLyrics,
    LyricOffset(i32),
    TogglePeekLyrics,
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    SeekBar { fraction: f32 },
    SelectEndpoint { flow: AudioFlow, device_id: String },
    NextEndpointPage(AudioFlow),
    CopyOtp,
    OpenNoticeDetail(usize),
    MailFilter(MailFilter),
    MailListPage(usize),
    RefreshMailbox,
    NextMailboxAccount,
    OpenMailboxWindow,
    OpenMail(String),
    BackToPanel,
    DeviceSubpage(bool),
    OpenDevicePage,
    StepQuota(bool),
    SelectQuota(usize),
    WorkspaceTab(bool),
    WorkspaceAction(lumi_core::event::WorkspaceAction),
    ToggleDeviceMonitor,
    RefreshDevices,
    RefreshWeather,
    WeatherTab(bool),
    WeatherPage(usize),
    WeatherHourlyNode(usize),
    PluginSlot(lumi_sdk::slots::SlotKey),
    PluginSurface,
    OpenClipboardHistory,
    DeviceFilter(usize),
    NextDevicePage,
    NextPluginPage,
}

const ROW_HEIGHT: f32 = 25.0;

mod dashboard;
mod mailbox;
mod motion;
mod slots;
mod weather;
const ROW_STRIDE: f32 = 28.0;
const AUDIO_OFFSET: f32 = 24.0;
const ROW_OFFSET: f32 = 22.0;

struct Palette {
    fill: D2D1_COLOR_F,
    island_border: D2D1_COLOR_F,
    surface_1: D2D1_COLOR_F,
    surface_2: D2D1_COLOR_F,
    surface_hover: D2D1_COLOR_F,
    ink: D2D1_COLOR_F,
    ink80: D2D1_COLOR_F,
    muted: D2D1_COLOR_F,
    status_text: D2D1_COLOR_F,
    battery_alert_text: D2D1_COLOR_F,
    subtle: D2D1_COLOR_F,
    divider: D2D1_COLOR_F,
    chip: D2D1_COLOR_F,
    chip_hover: D2D1_COLOR_F,
    tab_active: D2D1_COLOR_F,
    seg_pill_bg: D2D1_COLOR_F,
    seg_pill_shadow: D2D1_COLOR_F,
    seg_pill_highlight: D2D1_COLOR_F,
    dock_bg: D2D1_COLOR_F,
    dock_pill_bg: D2D1_COLOR_F,
    dock_pill_shadow: D2D1_COLOR_F,
    dock_pill_highlight: D2D1_COLOR_F,
    light_t: f32,
    shelf_tile_top: D2D1_COLOR_F,
    shelf_tile_bottom: D2D1_COLOR_F,
    track: D2D1_COLOR_F,
    btn_bg: D2D1_COLOR_F,
    btn_fg: D2D1_COLOR_F,
    accent: D2D1_COLOR_F,
    accent_soft: D2D1_COLOR_F,
    blue: D2D1_COLOR_F,
    emerald: D2D1_COLOR_F,
    amber: D2D1_COLOR_F,
    rose: D2D1_COLOR_F,
}

impl Palette {
    fn chip_fill(&self, hovered: bool) -> D2D1_COLOR_F {
        if hovered { self.chip_hover } else { self.chip }
    }

    fn battery_color(&self, percent: u8) -> D2D1_COLOR_F {
        if percent < 20 {
            self.rose
        } else if percent <= 35 {
            self.amber
        } else {
            self.emerald
        }
    }

    fn lerp(from: &Self, to: &Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        Self {
            fill: lerp_color(from.fill, to.fill, t),
            island_border: lerp_color(from.island_border, to.island_border, t),
            surface_1: lerp_color(from.surface_1, to.surface_1, t),
            surface_2: lerp_color(from.surface_2, to.surface_2, t),
            surface_hover: lerp_color(from.surface_hover, to.surface_hover, t),
            ink: lerp_color(from.ink, to.ink, t),
            ink80: lerp_color(from.ink80, to.ink80, t),
            muted: lerp_color(from.muted, to.muted, t),
            status_text: lerp_color(from.status_text, to.status_text, t),
            battery_alert_text: lerp_color(from.battery_alert_text, to.battery_alert_text, t),
            subtle: lerp_color(from.subtle, to.subtle, t),
            divider: lerp_color(from.divider, to.divider, t),
            chip: lerp_color(from.chip, to.chip, t),
            chip_hover: lerp_color(from.chip_hover, to.chip_hover, t),
            tab_active: lerp_color(from.tab_active, to.tab_active, t),
            seg_pill_bg: lerp_color(from.seg_pill_bg, to.seg_pill_bg, t),
            seg_pill_shadow: lerp_color(from.seg_pill_shadow, to.seg_pill_shadow, t),
            seg_pill_highlight: lerp_color(from.seg_pill_highlight, to.seg_pill_highlight, t),
            dock_bg: lerp_color(from.dock_bg, to.dock_bg, t),
            dock_pill_bg: lerp_color(from.dock_pill_bg, to.dock_pill_bg, t),
            dock_pill_shadow: lerp_color(from.dock_pill_shadow, to.dock_pill_shadow, t),
            dock_pill_highlight: lerp_color(from.dock_pill_highlight, to.dock_pill_highlight, t),
            light_t: from.light_t + (to.light_t - from.light_t) * t,
            shelf_tile_top: lerp_color(from.shelf_tile_top, to.shelf_tile_top, t),
            shelf_tile_bottom: lerp_color(from.shelf_tile_bottom, to.shelf_tile_bottom, t),
            track: lerp_color(from.track, to.track, t),
            btn_bg: lerp_color(from.btn_bg, to.btn_bg, t),
            btn_fg: lerp_color(from.btn_fg, to.btn_fg, t),
            accent: lerp_color(from.accent, to.accent, t),
            accent_soft: lerp_color(from.accent_soft, to.accent_soft, t),
            blue: lerp_color(from.blue, to.blue, t),
            emerald: lerp_color(from.emerald, to.emerald, t),
            amber: lerp_color(from.amber, to.amber, t),
            rose: lerp_color(from.rose, to.rose, t),
        }
    }

    fn new(light: bool) -> Self {
        if light {
            Self {
                fill: rgb(0xf8, 0xfa, 0xfc),
                island_border: rgba(0.059, 0.090, 0.165, 0.08),
                surface_1: rgba(0.059, 0.090, 0.165, 0.045),
                surface_2: rgba(0.059, 0.090, 0.165, 0.08),
                surface_hover: rgba(0.059, 0.090, 0.165, 0.10),
                ink: rgb(0x0f, 0x17, 0x2a),
                ink80: rgb(0x47, 0x55, 0x69),
                muted: rgb(0x64, 0x74, 0x8b),
                status_text: rgba(0.059, 0.090, 0.165, 0.68),
                battery_alert_text: rgb(0x9f, 0x12, 0x39),
                subtle: rgba(0.059, 0.090, 0.165, 0.30),
                divider: rgba(0.059, 0.090, 0.165, 0.07),
                chip: rgba(0.059, 0.090, 0.165, 0.045),
                chip_hover: rgba(0.059, 0.090, 0.165, 0.10),
                tab_active: rgba(1.0, 1.0, 1.0, 0.94),
                seg_pill_bg: rgba(1.0, 1.0, 1.0, 0.94),
                seg_pill_shadow: rgba(0.059, 0.090, 0.165, 0.12),
                seg_pill_highlight: rgba(1.0, 1.0, 1.0, 0.98),
                dock_bg: rgba(0.059, 0.090, 0.165, 0.055),
                dock_pill_bg: rgba(0.145, 0.388, 0.922, 0.15),
                dock_pill_shadow: rgba(0.145, 0.388, 0.922, 0.12),
                dock_pill_highlight: rgba(1.0, 1.0, 1.0, 0.85),
                light_t: 1.0,
                shelf_tile_top: rgba(1.0, 1.0, 1.0, 0.96),
                shelf_tile_bottom: rgba(0.945, 0.961, 0.976, 0.86),
                track: rgba(0.059, 0.090, 0.165, 0.09),
                btn_bg: rgb(0x0f, 0x17, 0x2a),
                btn_fg: rgb(0xff, 0xff, 0xff),
                accent: rgb(0x25, 0x63, 0xeb),
                accent_soft: rgba(0.145, 0.388, 0.922, 0.14),
                blue: rgb(0x25, 0x63, 0xeb),
                emerald: rgb(0x05, 0x96, 0x69),
                amber: rgb(0xd9, 0x77, 0x06),
                rose: rgb(0xe1, 0x1d, 0x48),
            }
        } else {
            Self {
                fill: rgb(0x0e, 0x11, 0x17),
                island_border: rgba(1.0, 1.0, 1.0, 0.08),
                surface_1: rgba(1.0, 1.0, 1.0, 0.048),
                surface_2: rgba(1.0, 1.0, 1.0, 0.085),
                surface_hover: rgba(1.0, 1.0, 1.0, 0.11),
                ink: rgb(0xf1, 0xf5, 0xf9),
                ink80: rgb(0x94, 0xa3, 0xb8),
                muted: rgb(0x64, 0x74, 0x8b),
                status_text: rgba(0.945, 0.961, 0.976, 0.62),
                battery_alert_text: rgb(0xfb, 0x71, 0x85),
                subtle: rgba(0.945, 0.961, 0.976, 0.34),
                divider: rgba(1.0, 1.0, 1.0, 0.08),
                chip: rgba(1.0, 1.0, 1.0, 0.048),
                chip_hover: rgba(1.0, 1.0, 1.0, 0.11),
                tab_active: rgba(1.0, 1.0, 1.0, 0.12),
                seg_pill_bg: rgba(1.0, 1.0, 1.0, 0.12),
                seg_pill_shadow: rgba(0.0, 0.0, 0.0, 0.26),
                seg_pill_highlight: rgba(1.0, 1.0, 1.0, 0.14),
                dock_bg: rgba(1.0, 1.0, 1.0, 0.055),
                dock_pill_bg: rgba(0.231, 0.510, 0.965, 0.28),
                dock_pill_shadow: rgba(0.231, 0.510, 0.965, 0.24),
                dock_pill_highlight: rgba(1.0, 1.0, 1.0, 0.16),
                light_t: 0.0,
                shelf_tile_top: rgba(1.0, 1.0, 1.0, 0.095),
                shelf_tile_bottom: rgba(1.0, 1.0, 1.0, 0.045),
                track: rgba(1.0, 1.0, 1.0, 0.14),
                btn_bg: rgb(0xf1, 0xf5, 0xf9),
                btn_fg: rgb(0x0f, 0x17, 0x2a),
                accent: rgb(0x3b, 0x82, 0xf6),
                accent_soft: rgba(0.231, 0.510, 0.965, 0.22),
                blue: rgb(0x3b, 0x82, 0xf6),
                emerald: rgb(0x34, 0xd3, 0x99),
                amber: rgb(0xf5, 0x9e, 0x0b),
                rose: rgb(0xfb, 0x71, 0x85),
            }
        }
    }
}

const fn rgba(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

const fn rgb(r: u8, g: u8, b: u8) -> D2D1_COLOR_F {
    rgba(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
}

fn with_alpha(color: D2D1_COLOR_F, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { a, ..color }
}

fn lerp_color(from: D2D1_COLOR_F, to: D2D1_COLOR_F, t: f32) -> D2D1_COLOR_F {
    let t = t.clamp(0.0, 1.0);
    D2D1_COLOR_F {
        r: from.r + (to.r - from.r) * t,
        g: from.g + (to.g - from.g) * t,
        b: from.b + (to.b - from.b) * t,
        a: from.a + (to.a - from.a) * t,
    }
}

fn rect(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}

fn rounded(rect: D2D_RECT_F, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect,
        radiusX: radius,
        radiusY: radius,
    }
}

fn contains(bounds: D2D_RECT_F, x: f32, y: f32) -> bool {
    x >= bounds.left && x < bounds.right && y >= bounds.top && y < bounds.bottom
}

const MEDIA_HITS: [IslandHit; 3] = [
    IslandHit::MediaPrev,
    IslandHit::MediaPlayPause,
    IslandHit::MediaNext,
];

fn notch_ear(width: f32, height: f32, state: &IslandState) -> f32 {
    if state.has_top_notch() {
        let (_, expanded_height) = state.expanded_size_dips();
        let expand_t = ((height - PEEK_SIZE.1) / (expanded_height - PEEK_SIZE.1).max(1.0)).clamp(0.0, 1.0);
        let target_ear = NOTCH_EAR + (EXPANDED_NOTCH_EAR - NOTCH_EAR) * expand_t;
        target_ear.min(width / 4.0).min(height * 0.45)
    } else {
        0.0
    }
}

const LYRIC_OFFSETS: [i32; 2] = [-500, 500];

struct Layout {
    #[allow(dead_code)]
    tier: LayoutTier,
    navigation: Option<navigation::Navigation>,
    size: (f32, f32),
    content: D2D_RECT_F,
    viewport: D2D_RECT_F,
    progress: D2D_RECT_F,
    header: D2D_RECT_F,
    settings: D2D_RECT_F,
    collapse: D2D_RECT_F,
    tabs: Vec<D2D_RECT_F>,
    dots: Vec<D2D_RECT_F>,
    player: D2D_RECT_F,
    transport: [D2D_RECT_F; 3],
    lyrics: D2D_RECT_F,
    peek_lyrics: D2D_RECT_F,
    volume: D2D_RECT_F,
    volume_bar: Option<D2D_RECT_F>,
    columns: [Column; 2],
}

impl Layout {
    fn new(width: f32, height: f32, state: &IslandState) -> Self {
        Self::for_page(width, height, state, state.panel_page())
    }

    // 每一帧用同一套几何计算绘制和命中，横滑时两侧页面各自保留侧栏宽度。
    fn for_page(width: f32, height: f32, state: &IslandState, index: usize) -> Self {
        let ear = notch_ear(width, height, state);
        let modern = state.island_icon_nav && height >= 236.0;
        let tier = LayoutTier::from_dimensions(width - 2.0 * ear, height, modern);
        let large = modern && tier == LayoutTier::Large;
        // 原型使用 border-box，内边距从 1 DIP 边框内侧计算。
        let border = if modern { 1.0 } else { 0.0 };
        let pad_x = if modern { primitives::ISLAND_PAD + border } else { 20.0 };
        let left = ear + pad_x;
        let right = width - ear - pad_x;
        let middle = (left + right) / 2.0;
        let top = if modern { pad_x } else { 42.0 };
        let viewport_top = if modern { primitives::ISLAND_PAD - 2.0 } else { 38.0 };
        let capacity = if state.plugin_cards.is_empty() { 4 } else { 3 };
        let content = rect(left, top, right, height - if modern { navigation::FOOTER + border } else { 22.0 });
        let dock = content.bottom - if modern { 36.0 } else { 30.0 };
        let pages = state.visible_pages();
        let page_count = pages.len();
        let navigation = modern.then(|| navigation::Navigation::new(content, &pages, index));
        let (settings, collapse) = if let Some(nav) = &navigation {
            let cy = (nav.bar.top + nav.bar.bottom) * 0.5;
            let btn = navigation::ACTION_BTN;
            let half = btn * 0.5;
            let s_left = nav.bar.right + navigation::GAP;
            let c_left = s_left + btn + navigation::GAP;
            (
                rect(s_left, cy - half, s_left + btn, cy + half),
                rect(c_left, cy - half, c_left + btn, cy + half),
            )
        } else {
            let cy = 22.0;
            (
                rect(right - 54.0, cy - 12.0, right - 30.0, cy + 12.0),
                rect(right - 24.0, cy - 12.0, right, cy + 12.0),
            )
        };
        let extra_width = |page| match page {
            IslandPage::Devices => 12.0,
            _ => 0.0,
        };
        let extra: f32 = pages.iter().copied().map(extra_width).sum();
        let tab_width = ((settings.left - 11.0 - left - extra) / page_count as f32).min(50.0);
        let is_std = tier == LayoutTier::Standard;
        let is_xl = tier == LayoutTier::ExtraLarge;
        let cover_size = if !modern {
            48.0
        } else if is_std {
            54.0
        } else if is_xl {
            116.0
        } else {
            92.0
        };
        let split = if modern && !is_std {
            content.left + (content.right - content.left) * 0.42
        } else {
            Self::media_split(content)
        };
        // 标准档将元数据放在封面右侧，另外两档放在下方。
        // 封面、进度条和播放器入口共享同一个垂直居中基准。
        let cover_to_track = cover_size + if is_std { 23.0 } else { 72.0 };
        let progress_top = if modern {
            let block_h = cover_to_track + 28.0;
            top + ((dock - 9.0 - top - block_h) * 0.5).max(0.0) + cover_to_track
        } else {
            top + 72.0
        };
        let player_rect = if !modern {
            rect(left + cover_size + 78.0, top + 32.0, split - 14.0, top + 52.0)
        } else {
            let py = progress_top - if is_std { 48.0 } else { 40.0 };
            let px = left + if is_std { 114.0 } else { 72.0 };
            rect(px, py, (px + 86.0).min(split - 12.0), py + 18.0)
        };
        let bar_w = if modern && !is_std { 80.0 } else if modern { 76.0 } else { 72.0 };
        let bar_cy = if modern { dock + 18.0 } else { dock + 16.0 };
        let bar_right = right - 4.0;
        let volume_bar = Some(rect(bar_right - bar_w, bar_cy - 2.0, bar_right, bar_cy + 2.0));
        let volume_btn = rect(bar_right - bar_w - 36.0, bar_cy - 14.0, bar_right - bar_w - 8.0, bar_cy + 14.0);
        let (col_top, col0_l, col0_r, col1_l, col1_r) = if modern && is_xl {
            let gap = 14.0;
            let col_w = (right - left - gap * 2.0) / 3.0;
            (top, left, left + col_w, left + col_w + gap, left + col_w * 2.0 + gap)
        } else if modern && !is_std {
            (top, left, middle - 8.0, middle + 8.0, right)
        } else {
            (top + AUDIO_OFFSET, left + 2.0, middle - 8.0, middle + 8.0, right - 2.0)
        };
        Self {
            tier,
            content,
            navigation,
            size: (width, height),
            viewport: rect(left - 6.0, viewport_top, right + 6.0, content.bottom + 2.0),
            progress: if modern {
                rect(left + 4.0, progress_top, split - 11.0, progress_top + 4.0)
            } else {
                rect(left, progress_top, split - 14.0, progress_top + 4.5)
            },
            header: if modern { rect(left, 0.0, right, viewport_top) } else { rect(left, 9.0, right, 34.0) },
            settings,
            collapse,
            tabs: if modern { Vec::new() } else { pages.into_iter().scan(left + 3.0, |x, page| {
                let width = tab_width + extra_width(page);
                let bounds = rect(*x, 12.0, *x + width - 3.0, 32.0);
                *x += width;
                Some(bounds)
            }).collect() },
            dots: (0..if modern { 0 } else { page_count }).map(|i| {
                let x = middle + (i as f32 - (page_count - 1) as f32 / 2.0) * (16.0_f32.min((right - left) / page_count as f32));
                rect(x - 8.0, height - 18.0, x + 8.0, height - 4.0)
            }).collect(),
            player: player_rect,
            transport: std::array::from_fn(|index| {
                if modern {
                    // 左侧歌词按钮和右侧音量组之间居中。
                    let offset = match tier {
                        LayoutTier::Standard => 7.0,
                        LayoutTier::Large => -37.0,
                        LayoutTier::ExtraLarge => 5.0,
                    };
                    let x = middle + offset + (index as f32 - 1.0) * 42.0;
                    let half = if index == 1 { 18.0 } else { 14.0 };
                    return rect(x - half, dock + 18.0 - half, x + half, dock + 18.0 + half);
                }
                let x = middle + (index as f32 - 1.0) * 48.0;
                rect(x - 16.0, dock, x + 16.0, dock + 32.0)
            }),
            lyrics: if modern {
                rect(left, dock + 7.0, left + 27.0, dock + 30.0)
            } else {
                rect(left, dock + 2.0, left + 28.0, dock + 30.0)
            },
            peek_lyrics: rect(right - 102.0, dock - 34.0, right - 6.0, dock - 12.0),
            volume: volume_btn,
            volume_bar,
            columns: [
                Column::new(col0_l, col0_r, col_top, capacity, state, AudioFlow::Render, large),
                Column::new(col1_l, col1_r, col_top, capacity, state, AudioFlow::Capture, large),
            ],
        }
    }

    fn media_split(area: D2D_RECT_F) -> f32 {
        (area.left + area.right) / 2.0
    }

    fn lyric_offset_buttons(&self) -> [D2D_RECT_F; 2] {
        let y = self.peek_lyrics.top;
        let x = self.peek_lyrics.left;
        [rect(x - 147.0, y, x - 106.0, y + 23.0), rect(x - 55.0, y, x - 14.0, y + 23.0)]
    }

    fn seek_strip(&self) -> D2D_RECT_F {
        let y = (self.progress.top + self.progress.bottom) / 2.0;
        rect(
            self.progress.left - 4.5,
            y - 7.0,
            self.progress.right + 4.5,
            y + 7.0,
        )
    }

    fn seek_fraction(&self, x: f32) -> f32 {
        ((x - self.progress.left) / (self.progress.right - self.progress.left)).clamp(0.0, 1.0)
    }

    fn volume_fraction(&self, x: f32) -> Option<f32> {
        let bar = self.volume_bar?;
        Some(((x - bar.left) / (bar.right - bar.left).max(1.0)).clamp(0.0, 1.0))
    }

    fn expanded_frame(width: f32, height: f32, state: &IslandState) -> (Self, f32, f32) {
        let (fixed_width, fixed_height) = state.expanded_size_dips();
        let (_, alpha) = content_alphas(height, state);
        let x = (width - fixed_width) / 2.0;
        let y = (height - fixed_height) / 2.0 - (1.0 - alpha) * 6.0;
        (Self::new(fixed_width, fixed_height, state), x, y)
    }
}

struct Column {
    large: bool,
    flow: AudioFlow,
    left: f32,
    right: f32,
    top: f32,
    start: usize,
    count: usize,
    page: usize,
    pages: usize,
}

impl Column {
    fn new(left: f32, right: f32, top: f32, capacity: usize, state: &IslandState, flow: AudioFlow, large: bool) -> Self {
        let len = state.devices(flow).len();
        let pages = len.div_ceil(capacity).max(1);
        let page = state.page(flow) % pages;
        let start = page * capacity;
        Self {
            large,
            flow,
            left,
            right,
            top,
            start,
            count: (len - start).min(capacity),
            page,
            pages,
        }
    }

    fn row(&self, index: usize) -> D2D_RECT_F {
        if self.large {
            let top = self.top + 21.0 + index as f32 * 36.0;
            return rect(self.left, top, self.right, top + 32.0);
        }
        let top = self.top + ROW_OFFSET + index as f32 * ROW_STRIDE;
        rect(self.left, top, self.right, top + ROW_HEIGHT)
    }

    fn pager(&self) -> Option<D2D_RECT_F> {
        (self.pages > 1).then(|| rect(self.right - 42.0, self.top, self.right, self.top + 20.0))
    }

    fn visible<'a>(&self, state: &'a IslandState) -> &'a [AudioEndpoint] {
        &state.devices(self.flow)[self.start..self.start + self.count]
    }
}

pub fn hit_test(width: f32, height: f32, x: f32, y: f32, state: &IslandState) -> Option<IslandHit> {
    if !contains(rect(0.0, 0.0, width, height), x, y) {
        return None;
    }
    if state.presentation.squeeze.is_some() {
        return Some(IslandHit::ToggleExpand);
    }
    let (compact_alpha, expanded_alpha) = content_alphas(height, state);
    if state.mode() != IslandMode::Expanded || expanded_alpha <= 0.0 {
        // 收起时目标模式先于画面改变。紧凑控件尚未出现前，只允许反向展开。
        if compact_alpha <= 0.0 && matches!(state.mode(), IslandMode::Idle | IslandMode::Peek) {
            return Some(IslandHit::ToggleExpand);
        }
        if state.quick_music_visible() && width - 2.0 * notch_ear(width, height, state) >= 232.0 {
            let right = width - notch_ear(width, height, state) - 14.0;
            if let Some((_, hit)) = quick_transport(right, height.min(36.0) / 2.0)
                .into_iter().zip(MEDIA_HITS).find(|(bounds, _)| contains(*bounds, x, y))
            {
                return Some(hit);
            }
        }
        return match state.mode() {
            IslandMode::Peek if state.pending_otp(Instant::now()).is_some() && x >= width - 90.0 => Some(IslandHit::CopyOtp),
            IslandMode::Peek
                if x <= (if state.has_top_notch() { NOTCH_EAR } else { 0.0 })
                    + state.robot_padding_left.clamp(4, 36) as f32
                    + 34.0 =>
            {
                Some(IslandHit::PokeRobot)
            }
            IslandMode::Peek if state.compact_slot().is_some_and(|item| item.spec.surface.is_some() && item.spec.action.is_some()) =>
                state.compact_slot().map(slots::hit_item),
            IslandMode::Idle | IslandMode::Peek => Some(IslandHit::ToggleExpand),
            IslandMode::Expanded if y < 32.0 => Some(IslandHit::ToggleExpand),
            _ => None,
        };
    }
    let (layout, offset_x, offset_y) = Layout::expanded_frame(width, height, state);
    let (x, y) = (x - offset_x, y - offset_y);
    if let Some(hit) = layout.navigation.as_ref().and_then(|nav| nav.hit(x, y)) {
        return Some(hit);
    }
    for (index, (tab, dot)) in layout.tabs.iter().copied().zip(layout.dots.iter().copied()).enumerate() {
        if contains(tab, x, y) || contains(dot, x, y) {
            return Some(IslandHit::PanelPage(index));
        }
    }
    if contains(layout.settings, x, y) {
        return Some(IslandHit::OpenSettings);
    }
    if contains(layout.collapse, x, y) {
        return Some(IslandHit::ToggleExpand);
    }
    if contains(layout.header, x, y) {
        return Some(IslandHit::DragHandle);
    }
    if !contains(layout.viewport, x, y) {
        return None;
    }
    if let Some(hit) = slots::notice_hit(state, &layout, x, y) {
        return Some(hit);
    }
    let page = state.panel_page();
    let shift = state.page_offset() - page as f32;
    if shift.abs() > 0.08 {
        return None;
    }
    let x = x + shift * (layout.viewport.right - layout.viewport.left);
    if state.panel_detail.is_some() && !mailbox::inline_preview(state, layout.tier) {
        return contains(panel_back(&layout), x, y).then_some(IslandHit::BackToPanel);
    }
    if state.plugin_tab(state.panel_page()).is_some() {
        return slots::plugin_tab_hit(state, &layout, x, y);
    }
    match state.current_page() {
        IslandPage::Media => {
            if state.seek_duration().is_some() && contains(layout.seek_strip(), x, y) {
                return Some(IslandHit::SeekBar { fraction: layout.seek_fraction(x) });
            }
            if state.show_lyric_controls {
                for (bounds, delta) in layout.lyric_offset_buttons().into_iter().zip(LYRIC_OFFSETS) {
                    if contains(bounds, x, y) {
                        return Some(IslandHit::LyricOffset(delta));
                    }
                }
                if contains(layout.peek_lyrics, x, y) {
                    return Some(IslandHit::TogglePeekLyrics);
                }
            }
            if contains(layout.lyrics, x, y) {
                return Some(IslandHit::TogglePanelLyrics);
            }
            if let Some(bar) = layout.volume_bar
                && music_volume_state(state).is_some()
            {
                let strip = rect(bar.left - 5.0, bar.top - 10.0, bar.right + 5.0, bar.bottom + 10.0);
                if contains(strip, x, y) {
                    let fraction = layout.volume_fraction(x).unwrap_or(0.0);
                    return Some(IslandHit::SetOutputVolume { fraction });
                }
            }
            if contains(layout.volume, x, y) && music_volume_state(state).is_some() {
                return Some(IslandHit::ToggleOutputMute);
            }
            if state.media.as_ref().is_some_and(|media| !media.source_app.is_empty())
                && contains(layout.player, x, y)
            {
                return Some(IslandHit::OpenPlayer);
            }
            state.media.as_ref()?;
            layout.transport.into_iter().zip(MEDIA_HITS)
                .find_map(|(bounds, action)| contains(bounds, x, y).then_some(action))
        }
        IslandPage::Weather => weather::hit_test(state, layout.content, layout.tier, x, y),
        IslandPage::Quota => quota_actions(&layout, state)
            .into_iter()
            .find_map(|action| contains(action.bounds, x, y).then_some(action.hit)),
        IslandPage::Devices => {
            if let Some(hit) = device_tabs(&layout, state).into_iter()
                .find_map(|action| contains(action.bounds, x, y).then_some(action.hit))
            {
                return Some(hit);
            }
            if state.show_device_tab && state.wireless_panel && layout.tier == LayoutTier::Standard {
                return wireless_actions(&layout, state)
                    .into_iter()
                    .find_map(|action| contains(action.bounds, x, y).then_some(action.hit));
            }
            if state.plugin_cards.len() > 2 && contains(card_next(plugin_card(&layout)), x, y) {
                return Some(IslandHit::NextPluginPage);
            }
            for column in &layout.columns {
                if column.pager().is_some_and(|bounds| contains(bounds, x, y)) {
                    return Some(IslandHit::NextEndpointPage(column.flow));
                }
                for (index, device) in column.visible(state).iter().enumerate() {
                    if contains(column.row(index), x, y) {
                        return Some(IslandHit::SelectEndpoint { flow: column.flow, device_id: device.id.clone() });
                    }
                }
            }
            None
        }
        IslandPage::Mail => mailbox::hit(layout.content, layout.tier, state, x, y),
        IslandPage::Companion => dashboard::hit(&layout, state, x, y),
        IslandPage::Extensions => slots::hit(state, &layout, x, y),
        IslandPage::Workspace => workspace_hit(&layout, state, x, y),
        IslandPage::Empty => None,
    }
}

#[derive(Clone, Copy)]
pub struct IslandFrame {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    surface_width: f32,
    strip_progress: f32,
}

impl IslandFrame {
    pub fn new(monitor: RECT, dpi: u32, state: &IslandState) -> Self {
        let (surface, content) = state.surface_geometry(monitor, dpi);
        let scale = 96.0 / dpi as f32;
        Self {
            x: (content.left - surface.left) as f32 * scale,
            y: (content.top - surface.top) as f32 * scale,
            width: (content.right - content.left) as f32 * scale,
            height: (content.bottom - content.top) as f32 * scale,
            strip_progress: 0.,
            surface_width: (surface.right.min(monitor.right) - surface.left) as f32 * scale,
        }
    }

    /// 在固定宽度的透明画布内展开布局。只改变布局边界，不缩放图标、字形或表情。
    pub fn spread_chat_strip(&mut self, original_x: f32, panel_width: f32, progress: f32) {
        let k = progress.clamp(0., 1.);
        self.strip_progress = k;
        self.x = original_x * (1. - k);
        self.width += (panel_width - self.width) * k;
        self.surface_width = panel_width;
    }

    /// 聊天面板提供背景和圆角。这里仅绘制原生缩略内容，避免再出现一层独立岛体。
    pub fn draw_chat_strip(&self, canvas: &Canvas, state: &IslandState, config: &Island, light: bool) -> Result<()> {
        canvas.with_font_family(Some(config.font_family.as_str()), || {
            canvas.with_translation(self.x, self.y, || {
                canvas.with_clip(rect(0., 0., self.width, self.height), || {
                    draw_compact_content(canvas, self.width, self.height, state, config, &Palette::new(light), self.strip_progress)
                })
            })?;
            slot_surfaces::draw_side_badges(canvas, self, state)
        })
    }

    pub fn hit_test(&self, x: f32, y: f32, state: &IslandState) -> Option<IslandHit> {
        self.side_badges(state).find_map(|(item, bounds)| contains(bounds, x, y).then(|| IslandHit::PluginSlot(item.key.clone())))
            .or_else(|| hit_test(self.width, self.height, x - self.x, y - self.y, state))
    }

    fn side_badges<'a>(&self, state: &'a IslandState) -> impl Iterator<Item = (&'a lumi_sdk::slots::PublishedSlot, D2D_RECT_F)> {
        let start = self.x + self.width + SIDE_BADGE_GAP;
        let top = self.y + 5.0;
        let available = self.surface_width - start;
        state.side_badges().enumerate().map_while(move |(index, item)| {
            let offset = index as f32 * SIDE_BADGE_STEP;
            (offset + SIDE_BADGE_SIZE <= available + 0.5).then(|| {
                let left = start + offset;
                (item, rect(left, top, left + SIDE_BADGE_SIZE, top + SIDE_BADGE_SIZE))
            })
        })
    }

    pub fn side_hit_bounds(&self, state: &IslandState) -> impl Iterator<Item = [f32; 4]> {
        self.side_badges(state).map(|(_, b)| [b.left, b.top, b.right, b.bottom])
    }

    pub fn slot_wheel(&self, x: f32, y: f32, state: &mut IslandState, forward: bool) -> Option<bool> {
        slots::wheel(self.width, self.height, x - self.x, y - self.y, state, forward)
    }

    pub fn companion_gaze(&self, x: f32, y: f32, state: &IslandState) -> [f32; 2] {
        let (layout, offset_x, offset_y) = Layout::expanded_frame(self.width, self.height, state);
        let robot = dashboard::Board::new(&layout, state.salary.is_some()).robot;
        let center_x = self.x + offset_x + (robot.left + robot.right) / 2.0;
        let center_y = self.y + offset_y + (robot.top + robot.bottom) / 2.0 - 6.0;
        [
            ((x - center_x) / ((robot.right - robot.left) / 2.0)).clamp(-1.0, 1.0),
            ((y - center_y) / ((robot.bottom - robot.top) / 2.0)).clamp(-1.0, 1.0),
        ]
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        contains(
            rect(self.x, self.y, self.x + self.width, self.y + self.height),
            x,
            y,
        )
    }

    /// 指针是否位于底部导航栏区域（该区域滚轮直接切换板块）。
    pub fn is_on_dock(&self, x: f32, y: f32, state: &IslandState) -> bool {
        if state.mode() != IslandMode::Expanded || content_alphas(self.height, state).1 <= 0.0 {
            return false;
        }
        let (layout, offset_x, offset_y) = Layout::expanded_frame(self.width, self.height, state);
        let (lx, ly) = (x - self.x - offset_x, y - self.y - offset_y);
        if let Some(nav) = &layout.navigation {
            let dock_band = rect(
                nav.bar.left - 8.0,
                nav.bar.top - 6.0,
                layout.collapse.right + 8.0,
                nav.bar.bottom + 14.0,
            );
            return contains(dock_band, lx, ly);
        }
        false
    }

    /// 指针是否位于包含垂直滚动列表的内容区（如邮件、剪贴板、插件列表），滚轮不得劫持切页。
    pub fn is_scrollable_content(&self, x: f32, y: f32, state: &IslandState) -> bool {
        if state.mode() != IslandMode::Expanded || content_alphas(self.height, state).1 <= 0.0 {
            return false;
        }
        let (layout, offset_x, offset_y) = Layout::expanded_frame(self.width, self.height, state);
        let (lx, ly) = (x - self.x - offset_x, y - self.y - offset_y);
        if !contains(layout.content, lx, ly) {
            return false;
        }
        matches!(
            state.current_page(),
            IslandPage::Mail | IslandPage::Workspace | IslandPage::Extensions
        )
    }

    /// 若指针位于支持局部左右跟手拖动换页的区域（标准/大档天气、标准/大档 AI 额度），返回当前布局档位。
    pub fn local_drag_tier(&self, x: f32, y: f32, state: &IslandState) -> Option<LayoutTier> {
        if state.mode() != IslandMode::Expanded
            || !self.contains(x, y)
            || content_alphas(self.height, state).1 <= 0.0
        {
            return None;
        }
        let (layout, offset_x, offset_y) = Layout::expanded_frame(self.width, self.height, state);
        let (lx, ly) = (x - self.x - offset_x, y - self.y - offset_y);
        if !contains(layout.content, lx, ly) {
            return None;
        }
        match (state.current_page(), layout.tier) {
            (IslandPage::Weather, LayoutTier::Standard) => (ly > layout.content.top + 42.0).then_some(layout.tier),
            (IslandPage::Weather, LayoutTier::Large) => {
                let left_limit = layout.content.left + (layout.content.right - layout.content.left) * (7.0 / 12.0);
                (ly > layout.content.top + 46.0 && lx <= left_limit).then_some(layout.tier)
            }
            (IslandPage::Quota, LayoutTier::Standard | LayoutTier::Large) => {
                (ly > layout.content.top + 28.0 && state.unique_quota_account_indices().len() > 1)
                    .then_some(layout.tier)
            }
            _ => None,
        }
    }

    pub fn page_swipe_width(&self, x: f32, y: f32, state: &IslandState) -> Option<f32> {
        if state.mode() != IslandMode::Expanded
            || !self.contains(x, y)
            || content_alphas(self.height, state).1 <= 0.0
        {
            return None;
        }
        let (layout, offset_x, offset_y) = Layout::expanded_frame(self.width, self.height, state);
        contains(
            layout.viewport,
            x - self.x - offset_x,
            y - self.y - offset_y,
        )
        .then_some(layout.viewport.right - layout.viewport.left)
    }

    pub fn seek_fraction(&self, x: f32, state: &IslandState) -> f32 {
        let (layout, offset_x, _) = Layout::expanded_frame(self.width, self.height, state);
        layout.seek_fraction(x - self.x - offset_x)
    }

    pub fn volume_fraction(&self, x: f32, state: &IslandState) -> Option<f32> {
        let (layout, offset_x, _) = Layout::expanded_frame(self.width, self.height, state);
        layout.volume_fraction(x - self.x - offset_x)
    }
}

fn expansion_alphas(height: f32, expanded_height: f32) -> (f32, f32) {
    let t = ((height - PEEK_SIZE.1) / (expanded_height - PEEK_SIZE.1)).clamp(0.0, 1.0);
    (
        (1.0 - t / 0.32).clamp(0.0, 1.0),
        ((t - 0.46) / (1.0 - 0.46)).clamp(0.0, 1.0),
    )
}

fn content_alphas(height: f32, state: &IslandState) -> (f32, f32) {
    let (_, expanded_height) = state.expanded_size_dips();
    let height = if state.mode() == IslandMode::Expanded
        && !state.is_size_animating()
        && height >= expanded_height - 0.5
    {
        expanded_height
    } else {
        height
    };
    expansion_alphas(height, expanded_height)
}

pub fn draw_island(
    canvas: &Canvas,
    frame: &IslandFrame,
    state: &IslandState,
    config: &Island,
) -> Result<()> {
    canvas.with_font_family(Some(config.font_family.as_str()), || {
        let draw = || {
            let (sx, sy) = match state.mode() {
                IslandMode::Expanded => (1.0, 1.0),
                IslandMode::Peek => {
                    // Keep text/lyrics crisp in compact music mode: apply a gentle,
                    // uniform breathing scale from the smoothed audio pulse instead
                    // of transferring the robot's vertical stretch or expression impulse.
                    let music_peek = is_playing(state)
                        && state.otp.is_none()
                        && state.toast.is_none()
                        && state.robot.motion_enabled();
                    let settle = ((PEEK_SIZE.1 + 14.0 - frame.height) / 14.0).clamp(0.0, 1.0);
                    let smooth_settle = settle * settle * (3.0 - 2.0 * settle);
                    let pulse = if music_peek {
                        state.music_pulse() * 0.014 * smooth_settle
                    } else {
                        0.0
                    };
                    let uniform = (state.robot.climb_progress * (1.0 + pulse)).clamp(0.30, 1.04);
                    (uniform, uniform)
                }
                _ => {
                    let stretch = state.robot.pose.body_stretch_y - 1.0;
                    let settle = ((PEEK_SIZE.1 + 14.0 - frame.height) / 14.0).clamp(0.0, 1.0);
                    let smooth_settle = settle * settle * (3.0 - 2.0 * settle);
                    let scale = (state.robot.climb_progress * (1.0 + stretch * smooth_settle)).clamp(0.30, 1.13);
                    match state.edge() {
                        DockEdge::Top | DockEdge::Bottom => (1.0, scale),
                        DockEdge::Left | DockEdge::Right => (scale, 1.0),
                    }
                }
            };
            if (sx - 1.0).abs() < 0.001 && (sy - 1.0).abs() < 0.001 {
                return draw_content(canvas, frame.width, frame.height, state, config);
            }
            let (x, y) = match state.edge() {
                DockEdge::Top => (frame.width / 2.0, 0.0),
                DockEdge::Bottom => (frame.width / 2.0, frame.height),
                DockEdge::Left => (0.0, frame.height / 2.0),
                DockEdge::Right => (frame.width, frame.height / 2.0),
            };
            canvas.with_jelly_transform(x, y, sx, sy, 0.0, 0.0, || {
                draw_content(canvas, frame.width, frame.height, state, config)
            })
        };
        canvas.with_translation(frame.x, frame.y, || {
            if let Some(squeeze) = state.presentation.squeeze {
                return motion::squeeze(canvas, frame.width, frame.height, state, squeeze,
                    config.robot_expressions, config.robot_gestures);
            }
            if let Some(entrance) = state.presentation.entrance.filter(|_| config.robot_face_motion) {
                return motion::entrance(canvas, frame.width, frame.height, state, entrance, config, draw);
            }
            if let Some((px, py, sx, sy, kx, ky)) =
                state.jelly_transform_params(frame.width, frame.height)
            {
                canvas.with_jelly_transform(px, py, sx, sy, kx, ky, draw)
            } else {
                draw()
            }
        })?;
        slot_surfaces::draw_side_badges(canvas, frame, state)
    })
}

fn draw_content(
    canvas: &Canvas,
    width: f32,
    height: f32,
    state: &IslandState,
    config: &Island,
) -> Result<()> {
    if state.mode() == IslandMode::Hidden || width < 2.0 || height < 2.0 {
        return Ok(());
    }
    let target_palette = Palette::new(state.light_mode);
    let sweep = state.theme_sweep().map(|(from_light, p)| {
        let ease = 1.0 - (1.0 - p.clamp(0.0, 1.0)).powi(3);
        (Palette::new(from_light), ease)
    });
    let palette = match &sweep {
        Some((from_palette, ease)) => Palette::lerp(from_palette, &target_palette, *ease),
        None => target_palette,
    };
    if state.standby_bar() && !state.is_size_animating() {
        return canvas.solid_round_rect(
            rounded(rect(0.0, 0.0, width, height), 1.75),
            with_alpha(palette.ink, 0.28),
        );
    }
    let (_, expanded_height) = state.expanded_size_dips();
    let corner =
        17.5 + (primitives::ISLAND_RADIUS - 17.5)
            * ((height - PEEK_SIZE.1) / (expanded_height - PEEK_SIZE.1)).clamp(0.0, 1.0);
    let radius = if config.style == "notch" {
        match state.edge() {
            DockEdge::Top | DockEdge::Bottom => corner.min(height).min(width / 2.0),
            DockEdge::Left | DockEdge::Right => corner.min(width).min(height / 2.0),
        }
    } else {
        corner.min(width.min(height) / 2.0)
    };
    let (tint, opacity) = ambient(state);
    let ear = notch_ear(width, height, state);
    let expand_t = ((height - IDLE_SIZE.1) / (expanded_height - IDLE_SIZE.1)).clamp(0.0, 1.0);
    let max_spread = 7.5 + 8.5 * expand_t;
    let max_offset = 2.5 + 5.0 * expand_t;
    let base_alpha = if state.light_mode { 0.020 } else { 0.030 };
    let steps = 12usize;
    for step in 0..steps {
        let t = (steps - step) as f32 / steps as f32;
        let spread = max_spread * t;
        let offset = max_offset * t;
        let falloff = (-2.4 * t * t).exp();
        let alpha = base_alpha * falloff;
        let (dx, dy) = match state.edge() {
            DockEdge::Top => (0.0, offset),
            DockEdge::Bottom => (0.0, -offset * 0.5),
            DockEdge::Left => (offset * 0.7, offset * 0.3),
            DockEdge::Right => (-offset * 0.7, offset * 0.3),
        };
        let shadow = rect(
            ear - spread * 0.45 + dx,
            (if state.edge() == DockEdge::Top && ear > 0.0 {
                offset * 0.25
            } else {
                -spread * 0.15 + dy
            })
            .max(0.0),
            width - ear + spread * 0.45 + dx,
            height + dy + spread * 0.35,
        );
        let shadow_color = if state.light_mode {
            rgba(0.059, 0.090, 0.165, alpha)
        } else {
            lerp_color(rgba(0.0, 0.0, 0.0, alpha), with_alpha(tint, alpha * (opacity * 1.45).clamp(0.18, 0.7)), 0.55)
        };
        canvas.solid_round_rect(rounded(shadow, radius + spread * 0.35), shadow_color)?;
    }
    // 贴屏边的圆角移到画布外，填充和玻璃描边共用边界，避免在刘海内再画一层胶囊。
    let mut shell = rect(ear, 0.0, width - ear, height);
    if config.style == "notch" {
        match state.edge() {
            DockEdge::Top => shell.top = -radius,
            DockEdge::Bottom => shell.bottom = height + radius,
            DockEdge::Left => shell.left = -radius,
            DockEdge::Right => shell.right = width + radius,
        }
    }
    let draw_shell = |fill: D2D1_COLOR_F| -> Result<()> {
        let skin = config.material_skin.as_str();
        let effective_fill = match skin {
            "liquid_glass" => with_alpha(fill, if state.light_mode { 0.80 } else { 0.72 }),
            "aurora_bar" => with_alpha(fill, if state.light_mode { 0.88 } else { 0.86 }),
            _ => fill,
        };
        if ear > 0.0 {
            canvas.fill_notch_with_ears(width, height, ear, radius, effective_fill)?;
        } else {
            canvas.solid_round_rect(rounded(shell, radius), effective_fill)?;
        }
        if skin == "liquid_glass" {
            let rim_bounds = rect(
                shell.left + 0.75,
                shell.top + 0.75,
                shell.right - 0.75,
                shell.bottom - 0.75,
            );
            let mut rim_dir = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F { x: rim_bounds.left, y: rim_bounds.top },
                endPoint: D2D_POINT_2F { x: rim_bounds.right, y: rim_bounds.bottom },
            };
            let mut rim = if state.light_mode {
                [
                    D2D1_GRADIENT_STOP { position: 0.0, color: rgba(1.0, 1.0, 1.0, 0.78) },
                    D2D1_GRADIENT_STOP { position: 0.5, color: rgba(0.85, 0.90, 0.96, 0.25) },
                    D2D1_GRADIENT_STOP { position: 1.0, color: rgba(0.49, 0.83, 0.99, 0.42) },
                ]
            } else {
                [
                    D2D1_GRADIENT_STOP { position: 0.0, color: rgba(1.0, 1.0, 1.0, 0.42) },
                    D2D1_GRADIENT_STOP { position: 0.5, color: rgba(1.0, 1.0, 1.0, 0.08) },
                    D2D1_GRADIENT_STOP { position: 1.0, color: rgba(0.22, 0.74, 0.97, 0.34) },
                ]
            };
            let mut rim_radius = radius;
            if ear > 0.0 {
                // 反向弧耳在 ear 以下才接上直边。高光从接点渐入，不在弧耳上切出竖线。
                rim_radius = radius.min(height - ear).min(width * 0.5 - ear);
                rim_dir.startPoint = D2D_POINT_2F { x: 0.0, y: ear };
                rim_dir.endPoint = D2D_POINT_2F { x: 0.0, y: height };
                rim[0].color.a = 0.0;
            }
            let shape = rounded(rim_bounds, (rim_radius - 0.75).max(0.0));
            canvas.with_clip(rect(0.0, 0.0, width, height), || {
                canvas.stroke_linear_round_rect(shape, rim_dir, &rim, 1.0)
            })?;
        } else if skin == "aurora_bar" {
            let strip = rect(ear + 10.0, (height - 2.6).max(0.0), (width - ear - 10.0).max(ear + 12.0), height);
            let dir = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F { x: strip.left, y: strip.top },
                endPoint: D2D_POINT_2F { x: strip.right, y: strip.top },
            };
            let stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: rgba(0.22, 0.74, 0.97, 0.0) },
                D2D1_GRADIENT_STOP { position: 0.28, color: rgba(0.22, 0.74, 0.97, 0.85) },
                D2D1_GRADIENT_STOP { position: 0.72, color: rgba(0.66, 0.55, 0.98, 0.85) },
                D2D1_GRADIENT_STOP { position: 1.0, color: rgba(0.66, 0.55, 0.98, 0.0) },
            ];
            canvas.linear_round_rect(rounded(strip, 1.3), dir, &stops)?;
        }
        Ok(())
    };
    if let Some((from_palette, ease)) = &sweep {
        let new_fill = Palette::new(state.light_mode).fill;
        draw_shell(from_palette.fill)?;
        let feather = (width * 0.24).clamp(28.0, 72.0);
        let lead = (width + feather) * *ease;
        let solid_right = (lead - feather).clamp(0.0, width);
        if solid_right > 0.0 {
            canvas.with_clip(rect(0.0, 0.0, solid_right, height), || draw_shell(new_fill))?;
        }
        let grad_left = (lead - feather).max(0.0);
        let grad_right = lead.min(width);
        if grad_right > grad_left + 0.5 {
            let body_clip = rect(ear, 0.0, width - ear, height);
            let mut shell_bounds = rect(ear, 0.0, width - ear, height);
            if ear > 0.0 {
                shell_bounds.top = -radius;
            }
            canvas.with_clip(body_clip, || {
                canvas.linear_round_rect(
                    rounded(shell_bounds, radius),
                    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: D2D_POINT_2F { x: lead - feather, y: 0.0 },
                        endPoint: D2D_POINT_2F { x: lead, y: 0.0 },
                    },
                    &[
                        D2D1_GRADIENT_STOP { position: 0.0, color: new_fill },
                        D2D1_GRADIENT_STOP { position: 0.55, color: lerp_color(new_fill, from_palette.fill, 0.45) },
                        D2D1_GRADIENT_STOP { position: 1.0, color: with_alpha(from_palette.fill, 0.0) },
                    ],
                )
            })?;
        }
    } else {
        draw_shell(palette.fill)?;
    }

    let bounds = rect(ear, 0.0, width - ear, height);
    let body_w = (width - 2.0 * ear).max(1.0);
    let glow_bounds = shell;
    if state.mode() == IslandMode::Expanded && config.material_skin == "default" && ear <= 0.0 {
        let rim = rect(
            shell.left + 0.5,
            shell.top + 0.5,
            shell.right - 0.5,
            shell.bottom - 0.5,
        );
        canvas.with_clip(bounds, || {
            canvas.stroke_round_rect(rounded(rim, (radius - 0.5).max(0.0)), palette.island_border, 1.0)
        })?;
    }
    let music_ambient = state.music_ambient_alpha();
    if music_ambient > 0.001 {
        // 全岛无缝氛围光（inset: 0）：与原型双径向光晕一致，切歌/切板块/切亮暗色平滑过渡。
        let album = peek_wave_color(state, &palette);
        let theme_scale = if state.light_mode { 0.62 } else { 1.0 };
        let k = music_ambient * theme_scale;
        canvas.with_clip(bounds, || {
            canvas.radial_round_rect(
                rounded(glow_bounds, radius),
                D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    center: D2D_POINT_2F {
                        x: ear + body_w * 0.16,
                        y: height * 0.24,
                    },
                    gradientOriginOffset: D2D_POINT_2F::default(),
                    radiusX: body_w * 0.74,
                    radiusY: height * 0.88,
                },
                &[
                    D2D1_GRADIENT_STOP { position: 0.0, color: with_alpha(album, 0.275 * k) },
                    D2D1_GRADIENT_STOP { position: 0.44, color: with_alpha(album, 0.095 * k) },
                    D2D1_GRADIENT_STOP { position: 0.78, color: with_alpha(album, 0.0) },
                ],
            )?;
            canvas.radial_round_rect(
                rounded(glow_bounds, radius),
                D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    center: D2D_POINT_2F {
                        x: ear + body_w * 0.88,
                        y: height * 0.82,
                    },
                    gradientOriginOffset: D2D_POINT_2F::default(),
                    radiusX: body_w * 0.68,
                    radiusY: height * 0.76,
                },
                &[
                    D2D1_GRADIENT_STOP { position: 0.0, color: with_alpha(album, 0.155 * k) },
                    D2D1_GRADIENT_STOP { position: 0.72, color: with_alpha(album, 0.0) },
                ],
            )
        })?;
    } else if state.mode() != IslandMode::Expanded {
        let glow_scale = if state.light_mode { 0.12 } else { 0.42 };
        let glow = |alpha| with_alpha(tint, alpha * glow_scale);
        canvas.with_clip(bounds, || {
            canvas.radial_round_rect(
                rounded(glow_bounds, radius),
                D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    center: D2D_POINT_2F { x: width * 0.5, y: height * 0.86 },
                    gradientOriginOffset: D2D_POINT_2F::default(),
                    radiusX: body_w * 0.68,
                    radiusY: height * 0.92,
                },
                &[
                    D2D1_GRADIENT_STOP { position: 0.0, color: glow(opacity) },
                    D2D1_GRADIENT_STOP { position: 0.55, color: glow(opacity * 0.28) },
                    D2D1_GRADIENT_STOP { position: 1.0, color: glow(0.0) },
                ],
            )
        })?;
    }
    let (compact_alpha, expanded_alpha) = content_alphas(height, state);
    if compact_alpha > 0.0 && !state.standby_bar() {
        canvas.with_clip(bounds, || {
            canvas.with_opacity(bounds, compact_alpha, || {
                draw_compact_content(canvas, width, height, state, config, &palette, 0.)
            })
        })?;
    } else if expanded_alpha > 0.0 {
        let (layout, x, y) = Layout::expanded_frame(width, height, state);
        canvas.with_clip(bounds, || {
            canvas.with_opacity(bounds, expanded_alpha, || {
                canvas.with_translation(x, y, || {
                    draw_expanded(canvas, expanded_height, state, config, &layout, &palette)
                })
            })
        })?;
    }
    draw_salary_particles(canvas, state)?;
    Ok(())
}

// 缩略态和岛内聊天共用同一绘制路径，保留实时状态图标、音乐、插件及机器人表情。
fn draw_compact_content(
    canvas: &Canvas, width: f32, height: f32, state: &IslandState, config: &Island, palette: &Palette,
    strip_progress: f32,
) -> Result<()> {
    let ear = notch_ear(width, height, state);
    if let Some(text) = &state.assistant_timer
        && state.otp.is_none() && state.toast.is_none()
        && matches!(state.compact_source, IslandMode::Idle | IslandMode::Peek)
    {
        return canvas.label(text, rect(ear, 0., width - ear, height.min(IDLE_SIZE.1)),
            config.compact_font_size_f32(), palette.ink);
    }
    match state.compact_source {
        IslandMode::Idle => draw_standby(
            canvas,
            rect(ear, 0.0, width - ear, height.min(IDLE_SIZE.1)),
            state,
            config,
            palette,
            strip_progress,
        ),
        IslandMode::Peek if width - 2.0 * ear >= 100.0 => draw_peek(
            canvas,
            rect(ear, 0.0, width - ear, height.min(if state.otp.is_some() || state.toast.is_some() { 40.0 } else { 36.0 })),
            state,
            config,
            palette,
        ),
        IslandMode::Peek => draw_robot(canvas, width / 2.0, height / 2.0, state, palette),
        _ => Ok(()),
    }
}

fn gold_color(light: bool) -> D2D1_COLOR_F {
    if light { rgb(0xd9, 0x77, 0x06) } else { rgb(0xfb, 0xbf, 0x24) }
}

fn draw_shimmer(canvas: &Canvas, bounds: D2D_RECT_F, radius: f32, progress: f32) -> Result<()> {
    let w = (bounds.right - bounds.left).max(1.0);
    let h = (bounds.bottom - bounds.top).max(1.0);
    let p = progress.clamp(0.0, 1.0);
    let ease = 1.0 - (1.0 - p).powi(3);
    let center_x = bounds.left + (-0.45 + 1.90 * ease) * w;
    let band = w * 0.42;
    let tilt = h * 0.28;
    let mask = canvas.rounded_rect_geometry(rounded(bounds, radius))?;
    canvas.with_masked_opacity(bounds, 1.0, Some(mask), || {
        canvas.linear_round_rect(
            rounded(bounds, radius),
            D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F { x: center_x - band, y: bounds.top },
                endPoint: D2D_POINT_2F { x: center_x + band + tilt, y: bounds.bottom },
            },
            &[
                D2D1_GRADIENT_STOP { position: 0.0, color: rgba(0.984, 0.749, 0.141, 0.0) },
                D2D1_GRADIENT_STOP { position: 0.44, color: rgba(0.984, 0.749, 0.141, 0.28) },
                D2D1_GRADIENT_STOP { position: 0.52, color: rgba(1.0, 1.0, 1.0, 0.24) },
                D2D1_GRADIENT_STOP { position: 1.0, color: rgba(0.984, 0.749, 0.141, 0.0) },
            ],
        )
    })
}

fn draw_odometer(
    canvas: &Canvas,
    state: &IslandState,
    amount: f64,
    bounds: D2D_RECT_F,
    base_font_size: f32,
    ink: D2D1_COLOR_F,
    center_align: bool,
) -> Result<()> {
    use crate::salary_fx::OdoSlot;

    let fallback_slots;
    let slots: &[OdoSlot] = if state.salary_fx.odometer.slots.is_empty() {
        let text = format!("{:.2}", amount.max(0.0));
        fallback_slots = text
            .chars()
            .map(|ch| {
                if ch == '.' {
                    OdoSlot::Dot
                } else {
                    let d = ch.to_digit(10).unwrap_or(0) as f32;
                    OdoSlot::Digit { current: d, target: d, velocity: 0.0 }
                }
            })
            .collect::<Vec<_>>();
        &fallback_slots
    } else {
        &state.salary_fx.odometer.slots
    };

    let prefix_w = canvas.label_width_semibold("¥", base_font_size * 0.78)?.max(6.0);
    let digit_w = canvas.label_width_semibold("8", base_font_size)?.max(6.0);
    let dot_w = canvas.label_width_semibold(".", base_font_size)?.max(3.5);
    let raw_w = prefix_w + 1.5 + slots.iter().map(|s| match s {
        OdoSlot::Dot => dot_w,
        OdoSlot::Digit { .. } => digit_w,
    }).sum::<f32>();
    let avail_w = (bounds.right - bounds.left - 4.0).max(1.0);
    let fit = (avail_w / raw_w.max(1.0)).min(1.0);
    let font_size = base_font_size * fit;
    let pw = prefix_w * fit;
    let dw = digit_w * fit;
    let dotw = dot_w * fit;
    let total_w = raw_w * fit;
    let line_h = (font_size * 1.18).min((bounds.bottom - bounds.top).max(font_size));
    let cy = (bounds.top + bounds.bottom) / 2.0;
    let start_x = if center_align {
        (bounds.left + bounds.right - total_w) / 2.0
    } else {
        bounds.left
    };
    let pop = state.salary_fx.odometer.pop_scale();
    let pivot_x = start_x + total_w / 2.0;

    canvas.with_clip(
        rect(bounds.left - 2.0, bounds.top - 2.0, bounds.right + 2.0, bounds.bottom + 2.0),
        || {
            canvas.with_jelly_transform(pivot_x, cy, pop, pop, 0.0, 0.0, || {
                let mut x = start_x;
                let prefix_box = rect(x, cy - line_h * 0.5, x + pw + 2.0, cy + line_h * 0.55);
                canvas.label_left("¥", prefix_box, font_size * 0.78, with_alpha(ink, 0.92))?;
                x += pw + 1.5 * fit;

                for slot in slots {
                    match *slot {
                        OdoSlot::Dot => {
                            let b = rect(x - 0.5, cy - line_h * 0.52, x + dotw + 0.5, cy + line_h * 0.52);
                            canvas.label(".", b, font_size, ink)?;
                            x += dotw;
                        }
                        OdoSlot::Digit { current, .. } => {
                            let win = rect(x - 1.5, cy - line_h * 0.54, x + dw + 1.5, cy + line_h * 0.54);
                            canvas.with_clip(win, || {
                                let base = current.floor();
                                let frac = current - base;
                                for step in [0_i32, 1_i32] {
                                    let digit_i = (base as i32 + step).rem_euclid(10);
                                    let dy = (step as f32 - frac) * line_h;
                                    if dy.abs() < line_h * 1.05 {
                                        let glyph = [b'0' + digit_i as u8];
                                        let s = std::str::from_utf8(&glyph).unwrap_or("0");
                                        let b = rect(x - 1.5, cy - line_h * 0.52 + dy, x + dw + 1.5, cy + line_h * 0.52 + dy);
                                        canvas.label(s, b, font_size, ink)?;
                                    }
                                }
                                Ok(())
                            })?;
                            x += dw;
                        }
                    }
                }
                Ok(())
            })
        },
    )
}

pub(crate) fn salary_fx_origin(state: &IslandState, from_button: bool) -> Option<(f32, f32)> {
    if !state.salary_visible() {
        return None;
    }
    let (width, height) = state.current_size_dips();
    if state.mode() != IslandMode::Expanded {
        return Some((width * 0.62, height * 0.50));
    }
    let (layout, x, y) = Layout::expanded_frame(width, height, state);
    let card = dashboard::Board::new(&layout, true).salary?;
    let (bounds, launch_y) = if from_button {
        let button = dashboard::coin_button_rect(card);
        (button, button.top)
    } else {
        (card, card.top + 45.0)
    };
    Some((x + (bounds.left + bounds.right) / 2.0, y + launch_y))
}

fn draw_salary_particles(canvas: &Canvas, state: &IslandState) -> Result<()> {
    use crate::salary_fx::ParticleKind;

    let show_coins = state.salary_visible();
    for p in &state.salary_fx.particles {
        let alpha = p.life.clamp(0.0, 1.0);
        if alpha <= 0.01 {
            continue;
        }
        match p.kind {
            ParticleKind::Coin3d { .. } | ParticleKind::Tag { .. } if !show_coins => {}
            ParticleKind::Coin3d { radius, spin, .. } => {
                let scale_x = spin.cos().abs().max(0.18);
                canvas.with_jelly_transform(p.x, p.y, scale_x, 1.0, 0.0, 0.0, || {
                    canvas.radial_ellipse(
                        D2D_POINT_2F { x: p.x, y: p.y },
                        radius * 1.45,
                        radius * 1.45,
                        rgba(0.984, 0.749, 0.141, 0.38 * alpha),
                        rgba(0.984, 0.749, 0.141, 0.0),
                    )?;
                    let coin_rect = rect(p.x - radius, p.y - radius, p.x + radius, p.y + radius);
                    canvas.linear_round_rect(
                        rounded(coin_rect, radius),
                        D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                            startPoint: D2D_POINT_2F { x: coin_rect.left, y: coin_rect.top },
                            endPoint: D2D_POINT_2F { x: coin_rect.right, y: coin_rect.bottom },
                        },
                        &[
                            D2D1_GRADIENT_STOP { position: 0.0, color: with_alpha(rgb(0xfe, 0xf0, 0x8a), alpha) },
                            D2D1_GRADIENT_STOP { position: 0.5, color: with_alpha(rgb(0xf5, 0x9e, 0x0b), alpha) },
                            D2D1_GRADIENT_STOP { position: 1.0, color: with_alpha(rgb(0xb4, 0x53, 0x09), alpha) },
                        ],
                    )?;
                    let inner_r = radius * 0.65;
                    canvas.stroke_round_rect(
                        rounded(rect(p.x - inner_r, p.y - inner_r, p.x + inner_r, p.y + inner_r), inner_r),
                        rgba(1.0, 1.0, 1.0, 0.55 * alpha),
                        1.0,
                    )
                })?;
            }
            ParticleKind::Dust { size, rot } => {
                let points: [D2D_POINT_2F; 8] = std::array::from_fn(|j| {
                    let a = rot + j as f32 * std::f32::consts::FRAC_PI_4;
                    let r = if j % 2 == 0 { size } else { size * 0.3 };
                    D2D_POINT_2F { x: p.x + a.cos() * r, y: p.y + a.sin() * r }
                });
                canvas.fill_polygon(&points, with_alpha(rgb(0xfd, 0xe0, 0x47), alpha))?;
            }
            ParticleKind::Tag { yuan } => {
                canvas.label(
                    &format!("+¥{yuan}"),
                    rect(p.x - 38.0, p.y - 9.0, p.x + 38.0, p.y + 9.0),
                    10.5,
                    with_alpha(rgb(0xfb, 0xbf, 0x24), alpha),
                )?;
            }
        }
    }
    Ok(())
}

fn draw_compact_salary(
    canvas: &Canvas,
    body: D2D_RECT_F,
    state: &IslandState,
    config: &Island,
    palette: &Palette,
) -> Result<()> {
    let Some(earned) = &state.salary else { return Ok(()) };
    let y = (body.top + body.bottom) / 2.0;
    let gold = gold_color(state.light_mode);
    let pad_left = config.robot_padding_left.clamp(4, 36) as f32;
    let pad_right = config.robot_padding_right.clamp(4, 36) as f32;
    let compact_font = config.compact_font_size_f32();

    // Left: mini robot
    let robot_x = body.left + pad_left + 16.0;
    canvas.with_jelly_transform(robot_x, y, 0.80, 0.80, 0.0, 0.0, || {
        draw_robot(canvas, robot_x, y, state, palette)
    })?;

    // Center: pulsing coin badge + rolling odometer
    let coin_x = robot_x + 24.0 + pad_right;
    let pulse = 1.0 + 0.055 * (state.salary_fx.pulse_phase * 2.6).sin();
    let coin_r = 8.0 * pulse;
    canvas.radial_ellipse(
        D2D_POINT_2F { x: coin_x, y },
        coin_r * 1.65,
        coin_r * 1.65,
        rgba(0.984, 0.749, 0.141, if state.light_mode { 0.24 } else { 0.36 }),
        rgba(0.984, 0.749, 0.141, 0.0),
    )?;
    let coin_rect = rect(coin_x - coin_r, y - coin_r, coin_x + coin_r, y + coin_r);
    canvas.linear_round_rect(
        rounded(coin_rect, coin_r),
        D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: D2D_POINT_2F { x: coin_rect.left, y: coin_rect.top },
            endPoint: D2D_POINT_2F { x: coin_rect.right, y: coin_rect.bottom },
        },
        &[
            D2D1_GRADIENT_STOP { position: 0.0, color: rgb(0xfd, 0xe6, 0x8a) },
            D2D1_GRADIENT_STOP { position: 0.55, color: rgb(0xf5, 0x9e, 0x0b) },
            D2D1_GRADIENT_STOP { position: 1.0, color: rgb(0xb4, 0x53, 0x09) },
        ],
    )?;
    canvas.label("¥", coin_rect, 9.5, rgb(0x45, 0x1a, 0x03))?;

    let odo_bounds = rect(coin_x + 12.0, body.top + 3.0, body.right - 36.0, body.bottom - 3.0);
    draw_odometer(canvas, state, earned.amount, odo_bounds, compact_font, gold, false)?;

    // Right: compact work progress ring + center gold dot
    let ring_x = body.right - 20.0;
    dashboard::ring(canvas, ring_x, y, 9.0, earned.progress, gold, palette.track)?;
    canvas.solid_round_rect(
        rounded(rect(ring_x - 2.5, y - 2.5, ring_x + 2.5, y + 2.5), 2.5),
        gold,
    )?;

    if let Some(shimmer) = state.salary_fx.shimmer {
        // 缩略态扫光严格跟随灵动岛当前形态（刘海态贴边平直、胶囊态四角圆润），不出现刘海内嵌胶囊圆角。
        let r = 16.0_f32.min((body.bottom - body.top) * 0.5);
        let mut shape = body;
        if config.style == "notch" {
            match state.edge() {
                DockEdge::Top => shape.top -= r,
                DockEdge::Bottom => shape.bottom += r,
                DockEdge::Left => shape.left -= r,
                DockEdge::Right => shape.right += r,
            }
        }
        canvas.with_clip(body, || draw_shimmer(canvas, shape, r, shimmer))?;
    }
    Ok(())
}

fn draw_standby(
    canvas: &Canvas,
    body: D2D_RECT_F,
    state: &IslandState,
    config: &Island,
    palette: &Palette,
    strip_progress: f32,
) -> Result<()> {
    if state.compact_salary_active() {
        return draw_compact_salary(canvas, body, state, config, palette);
    }
    let center = (body.left + body.right) / 2.0;
    let y = body.bottom / 2.0;
    use crate::state::StandbyStatus;
    let [left, right] = state.standby_statuses();
    let pad_shift = (config.robot_padding_left.clamp(4, 36) as f32
        - config.robot_padding_right.clamp(4, 36) as f32)
        / 2.0;
    let offset = match (left.len(), right.len()) {
        (1, 0) => 18.0,
        (0, 1) => -18.0,
        (l, r) => {
            let side = |n: usize| if n == 0 { 0.0 } else { 36.0 + (n - 1) as f32 * 28.0 };
            (side(l) - side(r)) / 2.0
        }
    } + pad_shift;
    // 单侧有状态时让表情移到另一端。两侧都有图标或只有表情时保留中间位置。
    let initial = center + offset;
    let target = match (left.is_empty(), right.is_empty()) {
        (true, false) => body.left + 25.,
        (false, true) => body.right - 25.,
        _ => center,
    };
    draw_robot(canvas, initial + (target - initial) * strip_progress, y, state, palette)?;
    let draw_icon = |x: f32, icon: StandbyStatus<'_>| -> Result<()> {
        match icon {
            StandbyStatus::Empty => draw_empty_slot(canvas, x, y, 7.0, 5.0),
            StandbyStatus::PluginQuota(fraction) => {
                draw_status_ring(canvas, x, y, fraction, palette.chip, palette.ink80)?;
                canvas.label("AI", rect(x - 9.0, y - 9.0, x + 9.0, y + 9.0), 8.0, palette.ink)
            }
            StandbyStatus::Device(device) => draw_battery_ring(
                canvas, x, y, device.kind,
                device.lowest_battery().map(|reading| reading.percent),
                device.is_charging(), 1.0, state, palette,
            ),
            StandbyStatus::Quota(item) => {
                let (_, accent) = quota_status(&item.status, palette);
                let bounds = rect(x - 10.0, y - 10.0, x + 10.0, y + 10.0);
                canvas.stroke_round_rect(rounded(bounds, 10.0), accent, 1.5)?;
                canvas.label("AI", rect(x - 9.0, y - 9.0, x + 9.0, y + 9.0), 8.0, palette.ink)
            }
        }
    };
    for (i, icon) in left.into_iter().enumerate() {
        draw_icon(body.left + 25.0 + i as f32 * 28.0, icon)?;
    }
    let right_len = right.len();
    for (i, icon) in right.into_iter().enumerate() {
        draw_icon(body.right - 25.0 - (right_len - 1 - i) as f32 * 28.0, icon)?;
    }
    Ok(())
}

fn draw_empty_slot(canvas: &Canvas, x: f32, y: f32, half_width: f32, half_height: f32) -> Result<()> {
    let bounds = rect(x - half_width, y - half_height, x + half_width, y + half_height);
    canvas.solid_round_rect(rounded(bounds, half_height), rgb(255, 255, 255))?;
    canvas.stroke_round_rect(rounded(bounds, half_height), with_alpha(rgb(22, 29, 42), 0.32), 1.0)
}

fn draw_status_ring(
    canvas: &Canvas, x: f32, y: f32, fraction: f32, track: D2D1_COLOR_F, accent: D2D1_COLOR_F,
) -> Result<()> {
    let radius = 9.5;
    let bounds = rect(x - radius, y - radius, x + radius, y + radius);
    canvas.stroke_round_rect(rounded(bounds, radius), track, 2.0)?;
    if fraction > 0.0 {
        let segments = (32.0 * fraction).ceil() as usize;
        let mut points = [(0.0, 0.0); 33];
        for (index, point) in points[..=segments].iter_mut().enumerate() {
            let angle = std::f32::consts::TAU * fraction * index as f32 / segments as f32;
            *point = (x + radius * angle.sin(), y - radius * angle.cos());
        }
        canvas.stroke_polyline(&points[..=segments], 2.1, accent)?;
    }
    Ok(())
}

fn ambient(state: &IslandState) -> (D2D1_COLOR_F, f32) {
    let sky = rgb(56, 189, 248);
    let green = rgb(16, 185, 129);
    let rose = rgb(244, 63, 94);
    let wallpaper = rgb(59, 130, 246);
    let quota = state.quota.first().and_then(|item| item.accent_rgb).map(|[r, g, b]| rgb(r, g, b)).unwrap_or(sky);
    let album = peek_wave_color(state, &Palette::new(state.light_mode));
    if state.mode() == IslandMode::Expanded {
        return match state.current_page() {
            IslandPage::Media => (album, 0.24),
            IslandPage::Weather => (sky, 0.22),
            IslandPage::Companion if state.robot.star_time > 0.0 => (rgb(251, 191, 36), 0.38),
            IslandPage::Quota => (quota, 0.22),
            IslandPage::Companion => (green, 0.20),
            IslandPage::Extensions => (sky, 0.22),
            IslandPage::Devices | IslandPage::Workspace => (sky, 0.20),
            IslandPage::Mail => (green, 0.20),
            IslandPage::Empty => (sky, 0.0),
        };
    }
    if state.mode() == IslandMode::Peek {
        if state.otp.is_some() {
            return (green, 0.34);
        }
        if let Some(toast) = &state.toast {
            return match toast.title.as_str() {
                "外设电量低" => (rose, 0.40 + (state.robot.elapsed * 8.0).sin() * 0.12),
                "壁纸已切换" => (wallpaper, 0.28),
                _ => (sky, 0.25),
            };
        }
        return (album, 0.24);
    }
    if state.compact_salary_active() {
        let gold = rgb(251, 191, 36);
        let glow = if state.salary_fx.shimmer.is_some() || !state.salary_fx.particles.is_empty() {
            0.36
        } else {
            0.18
        };
        return (gold, glow);
    }
    if state.low_battery() { (rose, 0.20) } else { (rgb(148, 163, 184), 0.12) }
}

#[allow(clippy::too_many_arguments)]
fn draw_battery_ring(
    canvas: &Canvas,
    x: f32,
    y: f32,
    kind: DeviceKind,
    percent: Option<u8>,
    charging: bool,
    opacity: f32,
    state: &IslandState,
    palette: &Palette,
) -> Result<()> {
    let dim = |color: D2D1_COLOR_F| with_alpha(color, color.a * opacity);
    let mut icon_color = if charging { dim(palette.emerald) } else { dim(palette.ink80) };
    let mut ring_color = icon_color;
    let fraction = percent.map_or(0.0, |level| f32::from(level.min(100)) / 100.0);
    if let Some(percent) = percent {
        let low_unplugged = !charging && percent < 20;
        let pulse = if low_unplugged {
            0.55 + 0.45 * (state.robot.elapsed * 5.8).sin().abs()
        } else {
            1.0
        };
        let base_color = if charging { palette.emerald } else { palette.battery_color(percent) };
        ring_color = with_alpha(base_color, pulse * opacity);
        if low_unplugged {
            icon_color = ring_color;
        }
    }
    draw_status_ring(canvas, x, y, fraction, dim(palette.track), ring_color)?;
    match kind {
        lumi_core::event::DeviceKind::Keyboard => {
            canvas.stroke_round_rect(rounded(rect(x - 4.8, y - 3.0, x + 4.8, y + 3.0), 1.2), icon_color, 1.25)?;
            canvas.stroke_polyline(&[(x - 2.4, y + 1.0), (x + 2.4, y + 1.0)], 1.2, icon_color)?;
        }
        _ => {
            canvas.stroke_round_rect(rounded(rect(x - 3.0, y - 4.4, x + 3.0, y + 4.4), 3.0), icon_color, 1.25)?;
            canvas.stroke_polyline(&[(x, y - 2.6), (x, y - 0.5)], 1.25, icon_color)?;
        }
    }
    Ok(())
}

fn draw_robot(canvas: &Canvas, x: f32, y: f32, state: &IslandState, palette: &Palette) -> Result<()> {
    draw_robot_face(canvas, x, y, state, palette, false)
}

fn draw_robot_face(
    canvas: &Canvas, x: f32, y: f32, state: &IslandState, palette: &Palette, companion: bool,
) -> Result<()> {
    let pose = state.robot.pose;
    let face_x = x + pose.eye_offset_x + pose.shake_x;
    let frame = state.robot.frame_index();
    let (prev_face, curr_face, t) = state.robot.expression_transition();
    // 搭子区自绘信号图标，通知表情沿用动态姿态，避免重复绘制位图中的信号。
    let face = |expression| match expression {
        Some(lumi_core::expressions::Expression::Notify) if companion => None,
        other => other,
    };
    let (prev_face, curr_face) = (face(prev_face), face(curr_face));
    let sy = pose.body_stretch_y.clamp(0.84, 1.18);
    let sx = (2.0 - sy).clamp(0.86, 1.16);

    let draw_face_bitmap = |face: lumi_core::expressions::Expression, scale: f32, dy: f32, alpha: f32| -> Result<()> {
        if alpha <= 0.01 {
            return Ok(());
        }
        if let Some(artwork) = super::robot_face::artwork(face, state.light_mode, frame) {
            let bitmap = canvas.artwork_bitmap(artwork)?;
            let cy = y + pose.eye_offset_y + dy;
            let half_w = 24.0 * sx * scale;
            let half_h = 12.0 * sy * scale;
            canvas.draw_bitmap_alpha(
                &bitmap,
                rect(face_x - half_w, cy - half_h, face_x + half_w, cy + half_h),
                alpha,
            );
        }
        Ok(())
    };

    let draw_procedural = |dy: f32, alpha: f32| -> Result<()> {
        if alpha <= 0.01 {
            return Ok(());
        }
        let ink = with_alpha(palette.ink, alpha);
        let eyes_y = y - 1.5 + pose.eye_offset_y + dy;
        let eye_gap = if companion { 12.0 } else { 12.8 };
        for side in [-1.0_f32, 1.0] {
            let eye_x = face_x + side * eye_gap;
            if pose.happy_eyes {
                let points: [(f32, f32); 9] = std::array::from_fn(|i| {
                    let t = i as f32 / 8.0;
                    (eye_x + (2.0 * t - 1.0) * 3.8, eyes_y + 1.5 - 11.4 * t * (1.0 - t))
                });
                canvas.stroke_polyline(&points, 2.2, ink)?;
            } else if pose.squeeze_eyes {
                let points = [
                    (eye_x + side * 3.0, eyes_y - 3.0),
                    (eye_x - side * 2.4, eyes_y),
                    (eye_x + side * 3.0, eyes_y + 3.0),
                ];
                canvas.stroke_polyline(&points, 2.1, ink)?;
            } else if pose.round_eyes {
                canvas.stroke_round_rect(rounded(rect(eye_x - 4.1, eyes_y - 4.1, eye_x + 4.1, eyes_y + 4.1), 4.1), ink, 2.0)?;
                canvas.solid_round_rect(rounded(rect(eye_x - 1.4, eyes_y - 1.4, eye_x + 1.4, eyes_y + 1.4), 1.4), ink)?;
            } else {
                let half_width: f32 = if companion { 5.2 } else { 3.2 };
                let half_height = ((if companion { 5.2 } else { 4.25 }) * pose.eye_height).max(0.7);
                let (ew, eh, er) = match state.face_skin.as_str() {
                    "pixel" => (half_width * 0.95, half_height.max(1.2), 0.6),
                    "minimal_line" => (half_width * 1.25, (half_height * 0.36).max(0.95), 0.95),
                    _ => (half_width, half_height, half_width.min(half_height)),
                };
                canvas.solid_round_rect(
                    rounded(rect(eye_x - ew, eyes_y - eh, eye_x + ew, eyes_y + eh), er),
                    ink,
                )?;
            }
        }
        let mouth_y = y + (if companion { 7.5 } else { 5.2 }) + 0.55 * pose.eye_offset_y + dy;
        let mouth_width = (if companion { 6.0 } else { 4.75 }) + 1.9 * pose.mouth_open;
        let mouth: [(f32, f32); 11] = std::array::from_fn(|i| {
            let t = i as f32 / 10.0;
            (
                face_x + (2.0 * t - 1.0) * mouth_width,
                mouth_y + (if companion { 16.0 } else { 8.6 }) * pose.mouth_curve * t * (1.0 - t)
                    + pose.mouth_wave * (t * std::f32::consts::TAU * 1.5).sin(),
            )
        });
        if pose.mouth_open > 0.28 {
            let open = (pose.mouth_open * 3.4).clamp(1.6, 3.8);
            canvas.solid_round_rect(
                rounded(rect(face_x - mouth_width * 0.72, mouth_y - 0.6, face_x + mouth_width * 0.72, mouth_y + open), open),
                ink,
            )?;
        } else {
            canvas.stroke_polyline(&mouth, if companion { 3.4 } else { 1.85 }, ink)?;
        }
        Ok(())
    };

    let draw_visual_body = || -> Result<()> {
        if t < 1.0 {
            let out_p = (t / 0.60).clamp(0.0, 1.0);
            let out_alpha = (1.0 - out_p).powi(2);
            let out_scale = 1.0 - 0.22 * out_p;
            let out_dy = 2.4 * out_p;
            match prev_face {
                Some(face) => draw_face_bitmap(face, out_scale, out_dy, out_alpha)?,
                None => draw_procedural(out_dy, out_alpha)?,
            }

            let start = crate::robot::RobotAnimator::FACE_FADE_IN_START;
            let in_p = ((t - start) / (1.0 - start)).clamp(0.0, 1.0);
            let in_alpha = 1.0 - (1.0 - in_p).powi(2);
            let s = 1.0 - in_p;
            let in_scale = (1.0 - s * s * (2.6 * s - 1.6)).clamp(0.74, 1.12);
            let in_dy = -(1.0 - in_p).powi(2) * 2.6;
            match curr_face {
                Some(face) => draw_face_bitmap(face, in_scale, in_dy, in_alpha)?,
                None => draw_procedural(in_dy, in_alpha)?,
            }
        } else {
            match curr_face {
                Some(face) => draw_face_bitmap(face, 1.0, 0.0, 1.0)?,
                None => draw_procedural(0.0, 1.0)?,
            }
        }
        if let Some((gesture, time)) = state.robot.gesture() {
            motion::draw_gesture(canvas, gesture, x, y, time, t, palette)?;
        } else if pose.hand_alpha > 0.02 {
            let hand_y = y + 12.5 + pose.hand_y_offset;
            canvas.solid_round_rects(
                [-22.0, 22.0].map(|offset| {
                    let hand_x = x + offset + pose.shake_x;
                    rounded(rect(hand_x - 5.2, hand_y - 3.0, hand_x + 5.2, hand_y + 3.0), 3.0)
                }),
                with_alpha(palette.ink, pose.hand_alpha),
            )?;
        }
        if let Some(fx) = state.robot.fx() {
            draw_robot_fx(canvas, fx, x, y, state.robot.elapsed, palette)?;
        }
        Ok(())
    };

    if state.robot.mirror_x() {
        canvas.with_jelly_transform(x, y, -1.0, 1.0, 0.0, 0.0, draw_visual_body)?;
    } else {
        draw_visual_body()?;
    }
    Ok(())
}

fn draw_robot_fx(
    canvas: &Canvas,
    fx: crate::RobotFx,
    x: f32,
    y: f32,
    elapsed: f32,
    palette: &Palette,
) -> Result<()> {
    use crate::RobotFx;
    let pulse = 0.5 + 0.5 * (elapsed * 5.0).sin();
    match fx {
        RobotFx::DotGreen => {
            canvas.solid_round_rect(
                rounded(rect(x + 22.0, y - 11.0, x + 27.0, y - 6.0), 2.5),
                with_alpha(rgb(0x22, 0xc5, 0x5e), 0.72 + 0.28 * pulse),
            )?;
        }
        RobotFx::DotOrange => {
            canvas.solid_round_rect(
                rounded(rect(x + 22.0, y - 11.0, x + 27.0, y - 6.0), 2.5),
                with_alpha(rgb(0xf9, 0x73, 0x16), 0.72 + 0.28 * pulse),
            )?;
        }
        RobotFx::DotGreenOrange => {
            canvas.solid_round_rect(
                rounded(rect(x + 21.0, y - 11.0, x + 25.5, y - 6.5), 2.25),
                with_alpha(rgb(0x22, 0xc5, 0x5e), 0.85),
            )?;
            canvas.solid_round_rect(
                rounded(rect(x + 26.5, y - 11.0, x + 31.0, y - 6.5), 2.25),
                with_alpha(rgb(0xf9, 0x73, 0x16), 0.85),
            )?;
        }
        RobotFx::AlertBlue => {
            canvas.solid_round_rect(
                rounded(rect(x + 22.0, y - 11.0, x + 27.0, y - 6.0), 2.5),
                with_alpha(rgb(0x38, 0xbd, 0xf8), 0.75 + 0.25 * pulse),
            )?;
        }
        RobotFx::ScanLine => {
            let sy = y - 8.0 + 16.0 * pulse;
            canvas.solid_round_rect(
                rounded(rect(x - 18.0, sy - 0.8, x + 18.0, sy + 0.8), 0.8),
                with_alpha(rgb(0x38, 0xbd, 0xf8), 0.55),
            )?;
        }
        RobotFx::CheckGreen => {
            canvas.solid_round_rect(
                rounded(rect(x + 22.0, y - 11.0, x + 27.0, y - 6.0), 2.5),
                rgb(0x22, 0xc5, 0x5e),
            )?;
        }
        RobotFx::ErrorRed | RobotFx::Anger => {
            canvas.solid_round_rect(
                rounded(rect(x + 22.0, y - 11.0, x + 27.0, y - 6.0), 2.5),
                with_alpha(rgb(0xef, 0x44, 0x44), 0.75 + 0.25 * pulse),
            )?;
        }
        RobotFx::Sweat => {
            let drop_y = y - 9.0 + (elapsed * 3.0).fract() * 4.5;
            canvas.solid_round_rect(
                rounded(rect(x + 22.5, drop_y, x + 26.0, drop_y + 4.8), 1.8),
                with_alpha(rgb(0x60, 0xa5, 0xfa), 0.85),
            )?;
        }
        RobotFx::Sparkle => {
            let r = 2.0 + 1.1 * pulse;
            canvas.solid_round_rect(
                rounded(rect(x + 23.0 - r, y - 9.5 - r, x + 23.0 + r, y - 9.5 + r), r),
                with_alpha(rgb(0xfb, 0xbf, 0x24), 0.85),
            )?;
        }
        RobotFx::Question | RobotFx::Sigh | RobotFx::Zzz | RobotFx::Steam => {
            let dot_y = y - 8.0 - 2.0 * pulse;
            canvas.solid_round_rect(
                rounded(rect(x + 22.5, dot_y, x + 26.5, dot_y + 4.0), 2.0),
                with_alpha(palette.ink, 0.55 + 0.3 * pulse),
            )?;
        }
    }
    Ok(())
}

fn is_playing(state: &IslandState) -> bool {
    state.media.as_ref().is_some_and(|media| media.is_playing)
}

fn album_cover(
    modern: bool,
    canvas: &Canvas,
    bounds: D2D_RECT_F,
    radius: f32,
    state: &IslandState,
) -> Result<()> {
    if let Some(artwork) = state
        .media
        .as_ref()
        .and_then(|media| media.artwork.as_ref())
    {
        match canvas.artwork_bitmap(artwork) {
            Ok(bitmap) => return canvas.rounded_bitmap(&bitmap, bounds, radius, 1.0),
            Err(error) if lumi_render::device::Device::is_loss(error.code()) => {
                return Err(error);
            }
            Err(_) => {}
        }
    }
    let color = state
        .media_accent_rgb()
        .map_or(rgb(0xe0, 0x52, 0xb8), |[r, g, b]| rgb(r, g, b));
    let size = bounds.bottom - bounds.top;
    let glyph_size = if modern { size * 0.35 } else { size * 0.53 };
    if modern {
        let direction = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: D2D_POINT_2F { x: bounds.left, y: bounds.top },
            endPoint: D2D_POINT_2F { x: bounds.right, y: bounds.bottom },
        };
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color },
            D2D1_GRADIENT_STOP { position: 1.0, color: rgb(0x1e, 0x29, 0x3b) },
        ];
        canvas.linear_round_rect(rounded(bounds, radius), direction, &stops)?;
    } else {
        canvas.solid_round_rect(rounded(bounds, radius), color)?;
    }
    canvas.label("♫", bounds, glyph_size, rgb(255, 255, 255))
}

fn pause_bars(
    canvas: &Canvas,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    ink: D2D1_COLOR_F,
) -> Result<()> {
    canvas.solid_round_rects(
        [x, x + width + 3.0].map(|left| {
            rounded(
                rect(left, y - height / 2.0, left + width, y + height / 2.0),
                width / 2.0,
            )
        }),
        ink,
    )
}

fn peek_wave_heights(state: &IslandState) -> [f32; 5] {
    state.wave_bars.map(|level| 4.0 + 13.5 * level)
}

fn peek_wave_color(state: &IslandState, palette: &Palette) -> D2D1_COLOR_F {
    let Some([r, g, b]) = state.media_accent_rgb() else {
        return palette.ink;
    };
    let (mut r, mut g, mut b) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    if state.light_mode {
        r *= 0.72;
        g *= 0.72;
        b *= 0.72;
    } else {
        r = 0.34 + 0.66 * r;
        g = 0.34 + 0.66 * g;
        b = 0.34 + 0.66 * b;
    }
    rgba(r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0), 1.0)
}

fn toast_text(state: &IslandState) -> Option<Cow<'_, str>> {
    state.toast.as_ref().map(|toast| {
        if toast.detail.is_empty() {
            Cow::Borrowed(toast.title.as_str())
        } else if toast.title == "外设电量低"
            && let Some((name, percent)) = toast.detail.rsplit_once(" · ")
            && percent
                .strip_suffix('%')
                .is_some_and(|n| n.parse::<u8>().is_ok_and(|v| v <= 100))
        {
            // 只调整紧凑单行，长设备名省略时仍能读到电量，历史详情保持原文。
            Cow::Owned(format!("{} · {percent} · {name}", toast.title))
        } else {
            Cow::Owned(format!("{} · {}", toast.title, toast.detail))
        }
    })
}

fn draw_peek(
    canvas: &Canvas,
    body: D2D_RECT_F,
    state: &IslandState,
    config: &Island,
    palette: &Palette,
) -> Result<()> {
    let pad_left = config.robot_padding_left.clamp(4, 36) as f32;
    let pad_right = config.robot_padding_right.clamp(4, 36) as f32;
    let compact_font = config.compact_font_size_f32();
    let left = body.left + pad_left;
    let right = body.right - 14.0;
    let y = body.bottom / 2.0;
    let robot_x = left + 16.0;
    let content_after_robot = robot_x + 10.0 + pad_right;
    if state.pending_otp(Instant::now()).is_some() && right - left >= 210.0 {
        canvas.with_jelly_transform(robot_x, y, 0.82, 0.82, 0.0, 0.0, || draw_robot(canvas, robot_x, y, state, palette))?;
        return draw_otp_banner(
            canvas,
            state,
            rect(content_after_robot, 2.0, right, body.bottom - 2.0),
            compact_font,
            palette,
        );
    }
    if let Some(toast) = &state.toast {
        canvas.with_jelly_transform(robot_x, y, 0.82, 0.82, 0.0, 0.0, || draw_robot(canvas, robot_x, y, state, palette))?;
        stars(canvas, robot_x, y, state)?;
        let text_color = if toast.title == "外设电量低" {
            palette.battery_alert_text
        } else {
            palette.ink
        };
        let text = toast_text(state).unwrap_or_default();
        return canvas.label_left(&text, rect(content_after_robot, 0.0, right, body.bottom), compact_font, text_color);
    }
    if let Some(item) = state.compact_slot() {
        canvas.with_jelly_transform(robot_x, y, 0.82, 0.82, 0.0, 0.0, || draw_robot(canvas, robot_x, y, state, palette))?;
        return slots::draw_compact(canvas, body, content_after_robot, compact_font, item, palette);
    }
    // Leave room for the companion's hand gestures before the album cover.
    let content_left = robot_x + 20.0 + pad_right;
    let quick = state.quick_music_visible() && body.right - body.left >= 232.0;
    let text_right = right - if quick { 110.0 } else { 22.0 };
    canvas.with_jelly_transform(robot_x, y, 0.78, 0.78, 0.0, 0.0, || draw_robot(canvas, robot_x, y, state, palette))?;
    if text_right <= content_left {
        return Ok(());
    }
    let playing = is_playing(state);
    let peek_lyric = state.peek_lyric(config);
    let text = peek_lyric
        .or_else(|| state.media.as_ref().map(|media| media.title.as_str()))
        .unwrap_or("Lumi");
    let badge_size = 20.0;
    let badge_gap = 10.0;
    let text_left = if text_right - content_left >= badge_size + badge_gap + 20.0 {
        let badge = rect(content_left, y - 10.0, content_left + badge_size, y + 10.0);
        album_cover(false, canvas, badge, 5.5, state)?;
        badge.right + badge_gap
    } else {
        content_left
    };
    let text_box = rect(text_left, 0.0, text_right, body.bottom);
    let (progress, outgoing, _) = state.lyric_transition();
    if peek_lyric.is_some() && progress < 1.0 {
        let travel = 11.0;
        canvas.with_clip(text_box, || {
            if let Some(old_line) = outgoing {
                let out_alpha = (1.0 - progress * 1.4).clamp(0.0, 1.0);
                if out_alpha > 0.0 {
                    let dy = -progress * travel;
                    canvas.label_left(
                        old_line,
                        rect(text_box.left, text_box.top + dy, text_box.right, text_box.bottom + dy),
                        compact_font,
                        with_alpha(palette.ink, out_alpha),
                    )?;
                }
            }
            let in_alpha = ((progress - 0.12) / 0.88).clamp(0.0, 1.0);
            if in_alpha > 0.0 {
                let dy = (1.0 - progress) * travel;
                canvas.label_left(
                    text,
                    rect(text_box.left, text_box.top + dy, text_box.right, text_box.bottom + dy),
                    compact_font,
                    with_alpha(palette.ink, in_alpha),
                )?;
            }
            Ok(())
        })?;
    } else {
        canvas.label_left(text, text_box, compact_font, palette.ink)?;
    }
    if quick {
        return draw_transport(canvas, quick_transport(right, y), state, palette);
    }
    let heights = peek_wave_heights(state);
    let eq_color = if playing { rgb(0xfb, 0x92, 0x3c) } else { with_alpha(palette.muted, 0.5) };
    let bars = [
        if playing { heights[0].clamp(4.0, 13.0) } else { 4.0 },
        if playing { heights[2].clamp(4.0, 13.0) } else { 4.0 },
        if playing { heights[4].clamp(4.0, 13.0) } else { 4.0 },
    ];
    let bar_w = 2.6;
    let bar_step = 4.6;
    let start = right - bar_w - 2.0 * bar_step;
    canvas.solid_round_rects(
        bars.into_iter().enumerate().map(|(i, h)| {
            let bx = start + i as f32 * bar_step;
            rounded(rect(bx, y + 6.5 - h, bx + bar_w, y + 6.5), bar_w / 2.0)
        }),
        eq_color,
    )
}

fn chip(canvas: &Canvas, state: &IslandState, palette: &Palette, bounds: D2D_RECT_F, label: &str, hit: IslandHit, active: bool) -> Result<()> {
    let hovered = state.hovered_hit.as_ref() == Some(&hit);
    let fill = if active { with_alpha(palette.blue, if hovered { 0.24 } else { 0.18 }) } else { palette.chip_fill(hovered) };
    canvas.solid_round_rect(rounded(bounds, 10.0), fill)?;
    canvas.label(label, bounds, 10.5, if active { palette.blue } else { palette.ink80 })
}

fn tab_pill(canvas: &Canvas, state: &IslandState, palette: &Palette, bounds: D2D_RECT_F, label: &str, page: usize, active: bool) -> Result<()> {
    let hovered = state.hovered_hit.as_ref() == Some(&IslandHit::PanelPage(page));
    if active {
        canvas.solid_round_rect(rounded(bounds, 10.0), palette.tab_active)?;
    } else if hovered {
        canvas.solid_round_rect(rounded(bounds, 10.0), with_alpha(palette.tab_active, 0.45))?;
    }
    canvas.label(label, bounds, 10.5, if active { palette.ink } else { palette.muted })
}

fn draw_expanded(
    canvas: &Canvas,
    _height: f32,
    state: &IslandState,
    config: &Island,
    layout: &Layout,
    palette: &Palette,
) -> Result<()> {
    let pages = state.visible_pages();
    if layout.navigation.is_none() {
        let tabs = rect(layout.tabs[0].left - 3.0, 9.0, layout.tabs[pages.len() - 1].right + 3.0, 35.0);
        canvas.solid_round_rect(rounded(tabs, 13.0), palette.chip)?;
        for (i, (&page, &tab)) in pages.iter().zip(&layout.tabs).enumerate() {
            if page == IslandPage::Empty {
                draw_empty_slot(canvas, (tab.left + tab.right) / 2.0, 22.0, (tab.right - tab.left) * 0.32, 5.0)?;
            } else {
                let label = state.plugin_tab(i).map_or(page.label(), |tab| tab.title.as_str());
                tab_pill(canvas, state, palette, tab, label, i, state.panel_page() == i)?;
            }
            if page == IslandPage::Mail && state.otp.is_some() {
                let x = tab.right - 2.0;
                canvas.solid_round_rect(rounded(rect(x - 2.5, 10.0, x + 2.5, 15.0), 2.5), rgb(244, 63, 94))?;
            }
        }
    }
    let s_hover = state.hovered_hit == Some(IslandHit::OpenSettings);
    let c_hover = state.hovered_hit == Some(IslandHit::ToggleExpand);
    if layout.navigation.is_some() {
        let s_r = (layout.settings.bottom - layout.settings.top) * 0.5;
        let s_bg = if s_hover { palette.surface_2 } else { palette.dock_bg };
        canvas.solid_round_rect(rounded(layout.settings, s_r), s_bg)?;
        navigation::draw_settings_icon(
            canvas,
            (layout.settings.left + layout.settings.right) * 0.5,
            (layout.settings.top + layout.settings.bottom) * 0.5,
            if s_hover { palette.ink } else { palette.ink80 },
        )?;
        let c_r = (layout.collapse.bottom - layout.collapse.top) * 0.5;
        let c_bg = if c_hover { palette.surface_2 } else { palette.dock_bg };
        canvas.solid_round_rect(rounded(layout.collapse, c_r), c_bg)?;
        navigation::draw_collapse_icon(
            canvas,
            (layout.collapse.left + layout.collapse.right) * 0.5,
            (layout.collapse.top + layout.collapse.bottom) * 0.5,
            if c_hover { palette.ink } else { palette.ink80 },
        )?;
    } else {
        canvas.solid_round_rect(rounded(layout.settings, 12.0), palette.chip_fill(s_hover))?;
        canvas.label("⚙", layout.settings, 12.0, palette.ink80)?;
        canvas.solid_round_rect(rounded(layout.collapse, 12.0), palette.chip_fill(c_hover))?;
        canvas.label("✕", layout.collapse, 10.5, palette.muted)?;
    }
    let offset = state.page_offset();
    for (i, dot) in layout.dots.iter().enumerate() {
        let x = (dot.left + dot.right) / 2.0;
        let y = (dot.top + dot.bottom) / 2.0;
        let amount = (1.0 - (i as f32 - offset).abs()).max(0.0);
        let half = 3.0 + 5.0 * amount;
        canvas.solid_round_rect(rounded(rect(x - half, y - 2.5, x + half, y + 2.5), 2.5), with_alpha(palette.ink, 0.30 + 0.70 * amount))?;
    }
    let width = layout.viewport.right - layout.viewport.left;
    let first = offset.floor() as usize;
    let (enter_progress, enter_dir) = state.panel_enter_transition();
    let use_slide_fade = layout.navigation.is_some() && !state.is_page_swiping();
    canvas.with_clip(layout.viewport, || {
        let draw_page = |index: usize, page: IslandPage| -> Result<()> {
            let other;
            let layout = if index != state.panel_page() && layout.navigation.as_ref().is_some_and(|nav|
                nav.inset() > 0.0 || matches!(page, IslandPage::Extensions | IslandPage::Empty)
            ) {
                other = Layout::for_page(layout.size.0, layout.size.1, state, index);
                &other
            } else {
                layout
            };
            if state.plugin_tab(index).is_some() {
                return slots::draw_plugin_tab(canvas, state, layout, palette, index);
            }
            if index == state.panel_page()
                && let Some(detail) = &state.panel_detail
                && !mailbox::inline_preview(state, layout.tier)
            {
                return match detail {
                    PanelDetail::Notice(notice) => draw_notice_detail(canvas, state, layout, palette, notice),
                    PanelDetail::Mail(detail) => mailbox::draw_detail(canvas, state, layout, palette, detail),
                };
            }
            match page {
                IslandPage::Media => draw_media(canvas, state, config, layout, palette),
                IslandPage::Weather => weather::draw(canvas, state, layout.content, layout.tier, palette),
                IslandPage::Quota => draw_quota(canvas, state, layout, palette),
                IslandPage::Devices => draw_device_panel(canvas, state, layout, palette),
                IslandPage::Workspace => draw_workspace(canvas, state, layout, palette),
                IslandPage::Mail => mailbox::draw(canvas, state, layout.content, layout.tier, palette),
                IslandPage::Companion => dashboard::draw(canvas, state, layout, palette),
                IslandPage::Extensions => slots::draw(canvas, state, layout, palette),
                IslandPage::Empty => Ok(()),
            }
        };
        if use_slide_fade {
            // 280ms ±18px 方向水平位移淡入过渡
            let eased = primitives::ease_out_cubic(enter_progress);
            let dx = enter_dir * 18.0 * (1.0 - eased);
            let index = state.panel_page();
            if let Some(&page) = pages.get(index) {
                canvas.with_opacity(layout.viewport, eased, || {
                    canvas.with_translation(dx, 0.0, || draw_page(index, page))
                })?;
            }
        } else {
            let visible = first..=offset.ceil() as usize;
            for position in visible {
                let index = state.slide_page(position);
                let Some(&page) = pages.get(index) else { continue };
                canvas.with_translation((position as f32 - offset) * width, 0.0, || {
                    draw_page(index, page)
                })?;
            }
        }
        if let Some((item, area)) = slots::notice(state, layout) {
            slots::draw_card(canvas, state, area, item, palette)?;
        }
        Ok(())
    })?;
    if let Some(nav) = &layout.navigation {
        nav.draw_bar(canvas, state, palette)?;
    }
    Ok(())
}

fn stars(canvas: &Canvas, x: f32, y: f32, state: &IslandState) -> Result<()> {
    if state.robot.star_time <= 0.0 {
        return Ok(());
    }
    let t = 1.0 - state.robot.star_time / 0.7;
    for i in 0..7 {
        let angle = i as f32 * std::f32::consts::TAU / 7.0 + 0.2;
        let distance = 12.0 + t * (34.0 + (i % 3) as f32 * 9.0);
        let cx = x + angle.cos() * distance;
        let cy = y + angle.sin() * distance * 0.56 + 17.0 * t * t - 8.0;
        let points: [D2D_POINT_2F; 8] = std::array::from_fn(|j| {
            let a = j as f32 * std::f32::consts::FRAC_PI_4 + t * 1.6;
            let radius = (if j % 2 == 0 { 5.0 } else { 1.6 }) * (1.0 - 0.4 * t);
            D2D_POINT_2F { x: cx + a.cos() * radius, y: cy + a.sin() * radius }
        });
        canvas.fill_polygon(&points, with_alpha(rgb(251, 191, 36), 1.0 - t))?;
    }
    Ok(())
}

fn card_next(card: D2D_RECT_F) -> D2D_RECT_F {
    rect(card.right - 27.0, card.top + 3.0, card.right - 4.0, card.top + 23.0)
}

struct MonitorAction {
    bounds: D2D_RECT_F,
    label: Cow<'static, str>,
    hit: IslandHit,
    active: bool,
}

fn wireless_actions(layout: &Layout, state: &IslandState) -> Vec<MonitorAction> {
    let mut actions = Vec::new();
    let right = layout.content.right;
    let top = layout.content.top;
    let pages = state.device_page_count();
    if pages > 1 {
        actions.push(MonitorAction {
            bounds: rect(right - 50.0, top, right, top + 22.0),
            label: format!("{}/{pages} ›", state.device_page + 1).into(),
            hit: IslandHit::NextDevicePage,
            active: false,
        });
    }
    actions
}

fn monitor_card(grid: D2D_RECT_F, index: usize) -> D2D_RECT_F {
    let gap = 8.0;
    let width = (grid.right - grid.left - gap) / 2.0;
    let height = (grid.bottom - grid.top - gap) / 2.0;
    let x = grid.left + (index % 2) as f32 * (width + gap);
    let y = grid.top + (index / 2) as f32 * (height + gap);
    rect(x, y, x + width, y + height)
}

fn quota_provider_label(provider: &str) -> &str {
    match provider.trim().to_ascii_lowercase().as_str() {
        "claude" | "claude_local" => "Claude",
        "codex" | "codex_local" | "codex_subscription" | "codex_cli" => "Codex",
        "gemini" | "gemini_local" | "gemini_web" | "gemini_code_assist" => "Gemini",
        "deepseek" => "DeepSeek",
        "kimi" | "moonshot" => "Kimi",
        "openrouter" => "OpenRouter",
        "mimo" => "小米 MiMo",
        "alibaba_token_plan" => "百炼 Token Plan",
        "copilot" => "GitHub Copilot",
        "volcengine_ark" => "火山方舟",
        "cursor" => "Cursor",
        "trae_cn" => "Trae CN",
        "qoder" => "Qoder",
        "grok" => "Grok",
        "antigravity" | "antigravity_local" | "antigravity_cli" => "Antigravity",
        _ => provider,
    }
}

fn quota_actions(layout: &Layout, state: &IslandState) -> Vec<MonitorAction> {
    let area = layout.content;
    let top = area.top;
    let mut actions = Vec::new();
    if !state.quota_enabled {
        return actions;
    }
    // 特大档双栏并行同屏展示，不渲染顶部分段切换。
    if layout.navigation.is_some() && layout.tier == LayoutTier::ExtraLarge {
        return actions;
    }
    let Some(selected) = state.quota.get(state.quota_page) else {
        return actions;
    };
    let mut accounts = Vec::new();
    for (index, item) in state.quota.iter().enumerate() {
        if !accounts.iter().any(|&(_, account): &(usize, &QuotaSnapshot)| same_quota_account(account, item)) {
            accounts.push((index, item));
        }
    }
    let current = accounts.iter().position(|&(_, item)| same_quota_account(item, selected)).unwrap_or(0);
    const ACCOUNTS_PER_PAGE: usize = 4;
    if accounts.len() > ACCOUNTS_PER_PAGE {
        for (left, forward) in [(area.left, false), (area.right - 22.0, true)] {
            actions.push(MonitorAction {
                bounds: rect(left, top, left + 22.0, top + primitives::SegmentedControl::HEIGHT),
                label: if forward { "›" } else { "‹" }.into(),
                hit: IslandHit::StepQuota(forward),
                active: false,
            });
        }
    }
    let tabs = &accounts[(current / ACCOUNTS_PER_PAGE) * ACCOUNTS_PER_PAGE..];
    let tab_count = tabs.len().min(ACCOUNTS_PER_PAGE);
    let labels: Vec<String> = tabs
        .iter()
        .take(tab_count)
        .map(|&(_, item)| {
            let provider = quota_provider_label(&item.provider);
            let account = item.source_account.trim();
            if account.is_empty()
                || account.eq_ignore_ascii_case(provider)
                || account == "本机登录"
            {
                provider.to_owned()
            } else if account.to_lowercase().contains(&provider.to_lowercase()) {
                account.replace("本机登录", "").trim().to_owned()
            } else if provider == "Antigravity" && account.contains("本机") {
                provider.to_owned()
            } else {
                format!("{provider} · {account}")
            }
        })
        .collect();
    let label_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
    let probe = primitives::SegmentedControl::new(area.left, top, &label_refs);
    let seg_w = probe.bounds.right - probe.bounds.left;
    let seg_left = (area.left + area.right - seg_w) * 0.5;
    let seg = primitives::SegmentedControl::new(seg_left.max(area.left), top, &label_refs);
    for (offset, (&(index, item), (_, b))) in tabs.iter().take(tab_count).zip(seg.items).enumerate() {
        actions.push(MonitorAction {
            bounds: b,
            label: labels[offset].clone().into(),
            hit: IslandHit::SelectQuota(index),
            active: same_quota_account(item, selected),
        });
    }
    actions
}

fn same_quota_account(a: &QuotaSnapshot, b: &QuotaSnapshot) -> bool {
    a.provider == b.provider && a.source_account == b.source_account
}

fn quota_status(status: &QuotaStatus, palette: &Palette) -> (&'static str, D2D1_COLOR_F) {
    match status {
        QuotaStatus::Ok => ("正常", palette.emerald),
        QuotaStatus::Warning => ("额度偏低", palette.amber),
        QuotaStatus::Exhausted => ("额度耗尽", palette.rose),
        QuotaStatus::Error(_) => ("数据不可用", palette.rose),
    }
}

fn quota_brand_artwork(brand: &str) -> Option<&'static std::sync::Arc<lumi_core::event::ArtworkBitmap>> {
    static DEEPSEEK: OnceLock<Option<std::sync::Arc<lumi_core::event::ArtworkBitmap>>> = OnceLock::new();
    static KIMI: OnceLock<Option<std::sync::Arc<lumi_core::event::ArtworkBitmap>>> = OnceLock::new();
    let (cache, svg) = match brand {
        "DeepSeek" => (&DEEPSEEK, include_str!("../../../../assets/icons/quota/deepseek.svg")),
        "Kimi" => (&KIMI, include_str!("../../../../assets/icons/quota/kimi.svg")),
        _ => return None,
    };
    cache.get_or_init(|| crate::rasterize_artwork(svg, 120, 120)).as_ref()
}

fn draw_quota_metric(
    canvas: &Canvas,
    state: &IslandState,
    area: D2D_RECT_F,
    item: &QuotaSnapshot,
    palette: &Palette,
) -> Result<()> {
    use crate::quota_windows::{balance_source, label, percent};

    let brand = quota_provider_label(&item.provider);
    let mark = rect(area.left + 46.0, area.top + 52.0, area.left + 138.0, area.top + 144.0);
    let accent = item.accent_rgb.map_or(palette.accent, |[r, g, b]| rgb(r, g, b));
    canvas.solid_round_rect(rounded(mark, 20.0), with_alpha(accent, 0.16))?;
    if let Some(artwork) = quota_brand_artwork(brand) {
        let bitmap = canvas.artwork_bitmap(artwork)?;
        let logo = rect(mark.left + 24.0, mark.top + 17.0, mark.right - 24.0, mark.top + 61.0);
        canvas.draw_bitmap(&bitmap, logo);
        let name = rect(mark.left, mark.top + 64.0, mark.right, mark.bottom - 7.0);
        canvas.label(brand, name, 11.0, palette.ink)?;
    } else {
        canvas.label(brand, mark, 13.0, palette.ink)?;
    }

    let left = area.left + 166.0;
    let right = area.right - 44.0;
    let at = |y, height| rect(left, area.top + y, right, area.top + y + height);
    let balance = balance_source(item);
    let title = if balance { "可用余额" } else { label(item) };
    canvas.label_left(title, at(44.0, 22.0), 12.0, palette.muted)?;

    if let QuotaStatus::Error(reason) = &item.status {
        canvas.label_left("数据不可用", at(69.0, 40.0), 22.0, palette.ink)?;
        return canvas.label_left_regular(reason, at(115.0, 40.0), 11.0, palette.rose);
    }

    let value = if balance && item.used.is_finite() {
        format!("{:.2} {}", item.used, item.unit)
    } else if let Some(value) = percent(item, state.quota_show_remaining) {
        format!("{:.0}%", value * 100.0)
    } else if !item.unit.is_empty() && item.used.is_finite() {
        format!("{:.2} {}", item.used, item.unit)
    } else {
        "—".into()
    };
    canvas.label_left(&value, at(66.0, 46.0), 30.0, palette.ink)?;
    let mut detail_y = 112.0;
    if let Some(details) = item.balance_details {
        for (caption, amount) in [("赠送余额", details.granted), ("充值余额", details.topped_up)] {
            if let Some(amount) = amount {
                canvas.label_left_regular(caption, at(detail_y, 20.0), 11.0, palette.muted)?;
                let detail = format!("{amount:.2} {}", item.unit);
                canvas.label_right(&detail, at(detail_y, 20.0), 11.0, palette.ink)?;
                detail_y += 20.0;
            }
        }
    } else if let Some(reset) = item.reset_at.as_deref().and_then(quota_reset_time) {
        canvas.label_left_regular(&reset, at(detail_y, 20.0), 11.0, palette.muted)?;
        detail_y += 20.0;
    }
    if item.status != QuotaStatus::Ok {
        let (status, tone) = quota_status(&item.status, palette);
        let status = if balance && item.status == QuotaStatus::Exhausted {
            "余额不可用"
        } else {
            status
        };
        canvas.label_left_regular(status, at(detail_y, 20.0), 11.0, tone)?;
    }
    Ok(())
}

fn quota_reset_time(value: &str) -> Option<String> {
    quota_reset_clock(value).map(|clock| format!("重置时间  {clock}"))
}

fn quota_reset_clock(value: &str) -> Option<String> {
    chrono::DateTime::parse_from_rfc3339(value).ok().map(|time| {
        time.with_timezone(&chrono::Local).format("%m-%d %H:%M").to_string()
    })
}

fn quota_ring_rows<'a>(state: &'a IslandState, item: &'a QuotaSnapshot) -> Vec<&'a QuotaSnapshot> {
    use crate::quota_windows::{balance_source, percent, windows};
    if balance_source(item) {
        return Vec::new();
    }
    let comparison = state.quota_comparison(item);
    if !comparison.is_empty() {
        return comparison;
    }
    let paired: Vec<&QuotaSnapshot> = windows(&state.quota, item)
        .into_iter()
        .flatten()
        .filter(|w| percent(w, state.quota_show_remaining).is_some())
        .collect();
    if !paired.is_empty() {
        return paired;
    }
    if percent(item, state.quota_show_remaining).is_some() {
        return vec![item];
    }
    Vec::new()
}

fn quota_ring_row_label(window: &QuotaSnapshot) -> &str {
    let raw = crate::quota_windows::label(window).trim();
    if !raw.is_empty() && raw != window.source_account {
        return raw;
    }
    match window.window_seconds {
        Some(18_000) => "5 小时窗口",
        Some(604_800) => "本周窗口",
        _ => quota_provider_label(&window.provider),
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_quota_rings_table(
    canvas: &Canvas,
    rows: &[&QuotaSnapshot],
    extras: &[&QuotaSnapshot],
    show_remaining: bool,
    cx: f32,
    cy: f32,
    outer_r: f32,
    ring_step: f32,
    tbl_left: f32,
    tbl_right: f32,
    min_top: f32,
    row_step: f32,
    title: Option<&str>,
    palette: &Palette,
) -> Result<()> {
    use crate::quota_windows::percent;
    let inks = [palette.blue, palette.emerald, palette.rose, palette.amber];
    let cell = |x, end, top| rect(x, top, end, top + 23.0);
    let ring_count = rows.len().min(4);
    let extra_rows = &extras[..extras.len().min(2)];
    let row_step = if ring_count + extra_rows.len() >= 5 {
        row_step.min(22.0)
    } else {
        row_step
    };
    let extra_step = 18.0;
    let title_h = if title.is_some() { 24.0 } else { 0.0 };
    let total_h =
        title_h + 23.0 + row_step * ring_count as f32 + extra_step * extra_rows.len() as f32;
    let block_top = (cy - total_h * 0.5).max(min_top);
    let header = if let Some(text) = title {
        canvas.label_left(text, cell(tbl_left, tbl_right, block_top), 12.0, palette.accent)?;
        block_top + 24.0
    } else {
        block_top
    };
    let metric = if show_remaining { "剩余" } else { "已用" };
    canvas.label_left("模型与周期", cell(tbl_left, tbl_right, header), 10.5, palette.muted)?;
    canvas.label_right(metric, cell(tbl_left, tbl_right - 96.0, header), 10.5, palette.muted)?;
    canvas.label_right("重置时间", cell(tbl_right - 92.0, tbl_right, header), 10.5, palette.muted)?;
    for (i, window) in rows.iter().take(4).enumerate() {
        let value = percent(window, show_remaining).unwrap_or_default();
        dashboard::ring(
            canvas,
            cx,
            cy,
            (outer_r - ring_step * i as f32).max(10.0),
            value,
            inks[i % inks.len()],
            palette.surface_2,
        )?;
        let y = header + row_step * (i + 1) as f32;
        let caption = quota_ring_row_label(window);
        canvas.label_left(caption, cell(tbl_left, tbl_right - 140.0, y), 11.0, inks[i % inks.len()])?;
        let amount = format!("{:.0}%", value * 100.0);
        canvas.label_right(&amount, cell(tbl_right - 138.0, tbl_right - 96.0, y), 11.0, palette.ink)?;
        let reset = window
            .reset_at
            .as_deref()
            .and_then(quota_reset_clock)
            .unwrap_or_else(|| "—".into());
        canvas.label_right(&reset, cell(tbl_right - 92.0, tbl_right, y), 10.5, palette.muted)?;
    }
    let extras_top = header + row_step * ring_count as f32 + 23.0;
    for (i, extra) in extra_rows.iter().enumerate() {
        let y = extras_top + extra_step * i as f32;
        let left_box = rect(tbl_left, y, tbl_right - 104.0, y + extra_step);
        let right_box = rect(tbl_right - 104.0, y, tbl_right, y + extra_step);
        let caption = quota_ring_row_label(extra);
        canvas.label_left_regular(caption, left_box, 10.0, palette.muted)?;
        match &extra.status {
            QuotaStatus::Error(reason) => {
                canvas.label_right(reason, right_box, 10.0, palette.rose)?;
            }
            _ if !extra.unit.is_empty() && extra.used.is_finite() => {
                let text = if extra.used.fract().abs() < 0.005 {
                    format!("{:.0} {}", extra.used, extra.unit)
                } else {
                    format!("{:.2} {}", extra.used, extra.unit)
                };
                canvas.label_right(&text, right_box, 10.0, palette.muted)?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn draw_quota(canvas: &Canvas, state: &IslandState, layout: &Layout, palette: &Palette) -> Result<()> {
    let area = layout.content;
    let Some(item) = state.quota.get(state.quota_page).filter(|_| state.quota_enabled) else {
        let message = if state.quota_enabled { "暂无额度数据" } else { "AI 额度监控未开启" };
        return canvas.label(message, area, 12.0, palette.muted);
    };
    use crate::quota_windows::{balance_source, percent};

    // 特大档：双栏并行（左 8/12 主平台同心圆环与明细表，右 4/12 次要平台状态卡）。
    if layout.navigation.is_some() && layout.tier == LayoutTier::ExtraLarge {
        let gap = 12.0;
        let left_w = (area.right - area.left - gap) * (8.0 / 12.0);
        let primary_card = rect(area.left, area.top, area.left + left_w, area.bottom);
        let side_col = rect(primary_card.right + gap, area.top, area.right, area.bottom);
        primitives::draw_soft_card(canvas, primary_card, palette)?;

        let accounts = state.unique_quota_account_indices();
        let primary = accounts
            .iter()
            .find_map(|&idx| {
                let cand = &state.quota[idx];
                (!state.quota_comparison(cand).is_empty()).then_some(cand)
            })
            .or_else(|| {
                accounts.iter().find_map(|&idx| {
                    let cand = &state.quota[idx];
                    (!quota_ring_rows(state, cand).is_empty()).then_some(cand)
                })
            })
            .unwrap_or(item);
        let title = {
            let p = quota_provider_label(&primary.provider);
            if primary.source_account.is_empty() || primary.source_account == p {
                p.to_owned()
            } else {
                format!("{p} · {}", primary.source_account)
            }
        };
        let primary_rows = quota_ring_rows(state, primary);
        if !primary_rows.is_empty() {
            let primary_extras = crate::quota_windows::extras(&state.quota, primary);
            let cx = primary_card.left + 84.0;
            let cy = (primary_card.top + primary_card.bottom) * 0.5;
            draw_quota_rings_table(
                canvas,
                &primary_rows,
                &primary_extras,
                state.quota_show_remaining,
                cx,
                cy,
                56.0,
                12.0,
                primary_card.left + 164.0,
                primary_card.right - 16.0,
                primary_card.top + 14.0,
                26.0,
                Some(&title),
                palette,
            )?;
        } else {
            draw_quota_metric(canvas, state, primary_card, primary, palette)?;
        }

        // 右栏：最多 2 张次要平台卡片（如 DeepSeek / Codex）
        let secondaries: Vec<&QuotaSnapshot> = accounts
            .iter()
            .filter_map(|&idx| {
                let cand = &state.quota[idx];
                (!same_quota_account(cand, primary)).then_some(cand)
            })
            .take(2)
            .collect();
        if secondaries.is_empty() {
            primitives::draw_soft_card(canvas, side_col, palette)?;
            canvas.label("未配置其他平台", side_col, 11.5, palette.muted)?;
        } else {
            let s_gap = 10.0;
            let count = secondaries.len();
            let card_h = ((side_col.bottom - side_col.top) - s_gap * (count - 1) as f32) / count as f32;
            let inks = [palette.blue, palette.emerald, palette.rose, palette.amber];
            for (i, sec) in secondaries.iter().enumerate() {
                let top = side_col.top + i as f32 * (card_h + s_gap);
                let card = rect(side_col.left, top, side_col.right, top + card_h);
                primitives::draw_soft_card(canvas, card, palette)?;
                let accent = sec.accent_rgb.map_or(palette.accent, |[r, g, b]| rgb(r, g, b));
                let brand = quota_provider_label(&sec.provider);
                let pad = 12.0;
                let head = rect(card.left + pad, card.top + 10.0, card.right - pad, card.top + 28.0);
                canvas.label_left(brand, head, 12.0, accent)?;
                let (st_label, st_color) = quota_status(&sec.status, palette);
                canvas.label_right(st_label, head, 10.0, st_color)?;

                let sec_rows = quota_ring_rows(state, sec);
                if !sec_rows.is_empty() {
                    let body_top = card.top + 32.0;
                    let cy = (body_top + card.bottom - 8.0) * 0.5;
                    let outer_r = ((card.bottom - body_top) * 0.36).clamp(24.0, 36.0);
                    let cx = card.left + pad + outer_r + 2.0;
                    let ring_step = if sec_rows.len() <= 2 { 10.0 } else { 8.0 };
                    let list_l = cx + outer_r + 12.0;
                    let list_r = card.right - pad;
                    let row_h = 20.0;
                    let list_top = cy - (sec_rows.len().min(4) as f32 * row_h) * 0.5;
                    for (j, window) in sec_rows.iter().take(4).enumerate() {
                        let value = percent(window, state.quota_show_remaining).unwrap_or_default();
                        let color = inks[j % inks.len()];
                        dashboard::ring(
                            canvas,
                            cx,
                            cy,
                            (outer_r - ring_step * j as f32).max(8.0),
                            value,
                            color,
                            palette.surface_2,
                        )?;
                        let y = list_top + j as f32 * row_h;
                        let row = rect(list_l, y, list_r, y + row_h);
                        canvas.label_left(quota_ring_row_label(window), rect(list_l, y, list_r - 40.0, y + row_h), 10.5, color)?;
                        let pct = format!("{:.0}%", value * 100.0);
                        canvas.label_right(&pct, row, 10.5, palette.ink)?;
                    }
                } else {
                    let is_bal = balance_source(sec);
                    let val_str = if is_bal && sec.used.is_finite() {
                        format!("{:.2} {}", sec.used, sec.unit)
                    } else {
                        "—".into()
                    };
                    let mid_y = (card.top + card.bottom) * 0.5;
                    canvas.label_left(&val_str, rect(card.left + pad, mid_y - 14.0, card.right - pad, mid_y + 14.0), 20.0, palette.ink)?;
                    let bar_y = card.bottom - 16.0;
                    let bar = rect(card.left + pad, bar_y, card.right - pad, bar_y + 5.0);
                    let frac = if is_bal { 0.72 } else { 0.0 };
                    draw_level(canvas, bar, frac, palette.surface_2, accent)?;
                }
            }
        }
        return Ok(());
    }

    // 标准 / 大档：顶部统一分段滑动胶囊 + 内容区支持局部左右跟手拖动换页。
    let actions = quota_actions(layout, state);
    let mut seg_labels = Vec::new();
    let mut active_seg = 0usize;
    let mut hovered_seg = None;
    let mut seg_left = area.left;
    let mut first_seg = true;
    for action in &actions {
        if let IslandHit::SelectQuota(idx) = action.hit {
            if first_seg {
                seg_left = action.bounds.left - 3.0;
                first_seg = false;
            }
            if action.active {
                active_seg = seg_labels.len();
            }
            if state.hovered_hit == Some(IslandHit::SelectQuota(idx)) {
                hovered_seg = Some(seg_labels.len());
            }
            seg_labels.push(action.label.as_ref());
        } else {
            chip(canvas, state, palette, action.bounds, &action.label, action.hit.clone(), action.active)?;
        }
    }
    if !seg_labels.is_empty() {
        let seg = primitives::SegmentedControl::new(seg_left, area.top, &seg_labels);
        let ind = if !state.is_quota_seg_animating()
            || (state.quota_seg_pos() - active_seg as f32).abs() > seg_labels.len() as f32
        {
            active_seg as f32
        } else {
            state.quota_seg_pos()
        };
        seg.draw(canvas, active_seg, ind, hovered_seg, palette)?;
    }

    let drag_dx = state.local_drag_dx();
    let body_clip = rect(area.left, area.top + 26.0, area.right, area.bottom);
    canvas.with_clip(body_clip, || {
        canvas.with_translation(drag_dx, 0.0, || {
            let rows = quota_ring_rows(state, item);
            if !rows.is_empty() {
                let extras = crate::quota_windows::extras(&state.quota, item);
                let large = layout.tier == LayoutTier::Large;
                let left = area.left + if large { 148.0 } else { 154.0 };
                let right = area.right - if large { 8.0 } else { 28.0 };
                let cy = (area.top + 32.0 + area.bottom) * 0.5;
                let step = if large { 22.0 } else { 25.0 };
                let cx = area.left + if large { 70.0 } else { 80.0 };
                let outer_r = if large { 54.0 } else { 46.0 };
                return draw_quota_rings_table(
                    canvas,
                    &rows,
                    &extras,
                    state.quota_show_remaining,
                    cx,
                    cy,
                    outer_r,
                    11.0,
                    left,
                    right,
                    area.top + 34.0,
                    step,
                    None,
                    palette,
                );
            }
            draw_quota_metric(canvas, state, area, item, palette)
        })
    })
}

fn device_tabs(layout: &Layout, state: &IslandState) -> Vec<MonitorAction> {
    let area = layout.content;
    if !state.show_device_tab || (layout.navigation.is_some() && layout.tier != LayoutTier::Standard) {
        return Vec::new();
    }
    let seg = primitives::SegmentedControl::new(area.left, area.top, &["音频", "无线外设"]);
    [(false, "音频"), (true, "无线外设")]
        .into_iter()
        .zip(seg.items)
        .map(|((wireless, title), (_, b))| MonitorAction {
            bounds: b,
            label: title.into(),
            hit: IslandHit::DeviceSubpage(wireless),
            active: state.wireless_panel == wireless,
        })
        .collect()
}

fn draw_device_panel(canvas: &Canvas, state: &IslandState, layout: &Layout, palette: &Palette) -> Result<()> {
    let tabs = device_tabs(layout, state);
    if !tabs.is_empty() {
        let seg = primitives::SegmentedControl::new(layout.content.left, layout.content.top, &["音频", "无线外设"]);
        let active = usize::from(state.wireless_panel);
        let hovered = match state.hovered_hit {
            Some(IslandHit::DeviceSubpage(false)) => Some(0),
            Some(IslandHit::DeviceSubpage(true)) => Some(1),
            _ => None,
        };
        seg.draw(canvas, active, active as f32, hovered, palette)?;
    }
    if layout.navigation.is_some() && layout.tier == LayoutTier::ExtraLarge {
        // 特大档：输出 + 输入 + 无线外设三栏同屏
        draw_audio(canvas, state, layout, palette)?;
        let area = layout.content;
        let gap = 14.0;
        let col_w = (area.right - area.left - gap * 2.0) / 3.0;
        let periph = rect(area.left + (col_w + gap) * 2.0, area.top, area.right, area.bottom);
        draw_wireless_column(canvas, state, periph, palette)
    } else if state.show_device_tab && state.wireless_panel && layout.tier == LayoutTier::Standard {
        draw_devices(canvas, state, layout, palette)
    } else {
        draw_audio(canvas, state, layout, palette)
    }
}

/// 特大档第三栏：无线外设电量卡片列。
fn draw_wireless_column(
    canvas: &Canvas,
    state: &IslandState,
    area: D2D_RECT_F,
    palette: &Palette,
) -> Result<()> {
    canvas.label_left_regular(
        "无线外设电量",
        rect(area.left + 4.0, area.top, area.right, area.top + 20.0),
        10.5,
        palette.muted,
    )?;
    let devices = state.filtered_wireless_devices();
    if !state.devices_enabled || devices.is_empty() {
        let box_rect = rect(area.left, area.top + 24.0, area.right, area.top + 78.0);
        primitives::draw_soft_card(canvas, box_rect, palette)?;
        return canvas.label("暂无已连接外设", box_rect, 11.0, palette.muted);
    }
    let mut y = area.top + 24.0;
    for device in devices.into_iter().take(4) {
        let card = rect(area.left, y, area.right, y + 52.0);
        if card.bottom > area.bottom {
            break;
        }
        primitives::draw_soft_card(canvas, card, palette)?;
        let battery = device.lowest_battery();
        let charging = device.online && device.is_charging();
        let value: Cow<'_, str> = if !device.online {
            "离线".into()
        } else if let Some(b) = battery {
            Cow::Owned(battery_text(b))
        } else {
            "已连接".into()
        };
        let color = if !device.online {
            palette.muted
        } else if let Some(b) = battery {
            palette.battery_color(b.percent)
        } else {
            palette.emerald
        };
        let transport = match device.transport {
            DeviceTransport::Bluetooth => "蓝牙",
            DeviceTransport::BluetoothLe => "BLE",
            DeviceTransport::UsbReceiver => "2.4G",
        };
        let sub = if charging {
            format!("{transport} · 充电中")
        } else if device.online {
            format!("{transport} · 已连接")
        } else {
            format!("{transport} · 已离线")
        };
        canvas.label_left(&device.name, rect(card.left + 12.0, card.top + 8.0, card.right - 56.0, card.top + 26.0), 11.5, palette.ink)?;
        canvas.label_left_regular(&sub, rect(card.left + 12.0, card.top + 27.0, card.right - 56.0, card.bottom - 8.0), 9.5, palette.muted)?;
        canvas.label_right(&value, rect(card.right - 54.0, card.top + 8.0, card.right - 12.0, card.bottom - 8.0), 13.0, color)?;
        y = card.bottom + 8.0;
    }
    Ok(())
}

fn battery_text(reading: BatteryReading) -> String {
    let charging = if reading.charging == Some(true) { "⚡" } else { "" };
    format!("{charging}{}%", reading.percent)
}

fn draw_devices(canvas: &Canvas, state: &IslandState, layout: &Layout, palette: &Palette) -> Result<()> {
    let devices = state.filtered_wireless_devices();
    let actions = wireless_actions(layout, state);
    for action in actions {
        chip(canvas, state, palette, action.bounds, &action.label, action.hit, action.active)?;
    }
    let area = layout.content;
    let grid = rect(area.left, area.top + 29.0, area.right, area.bottom - 4.0);
    if !state.devices_enabled || devices.is_empty() {
        let message = if state.devices_enabled {
            "暂未检测到已连接的无线外设 · 可在设置中心管理与扫描"
        } else {
            "无线外设监控已关闭 · 请在设置中心开启"
        };
        canvas.solid_round_rect(rounded(grid, 10.0), palette.chip)?;
        return canvas.label(message, grid, 11.0, palette.muted);
    }
    let start = state.device_page * MONITOR_PAGE_SIZE;
    for (index, device) in devices.into_iter().skip(start).take(MONITOR_PAGE_SIZE).enumerate() {
        let card = monitor_card(grid, index);
        let left = card.left + 43.0;
        let right = card.right - 10.0;
        let top = card.top;
        let battery = device.lowest_battery();
        let charging = device.online && device.is_charging();
        let ink = if device.online { palette.ink } else { palette.muted };
        let value: Cow<'_, str> = if !device.online {
            "离线".into()
        } else if charging {
            battery.map_or(Cow::Borrowed("⚡充电中"), |reading| Cow::Owned(battery_text(reading)))
        } else {
            battery.map_or(Cow::Borrowed("已连接"), |reading| Cow::Owned(battery_text(reading)))
        };
        let value_color = if !device.online {
            palette.muted
        } else if charging {
            palette.emerald
        } else if let Some(reading) = battery {
            if reading.percent < 20 { palette.rose } else { palette.ink }
        } else {
            palette.ink
        };
        let detail = if state.device_show_earbuds_detail
            && (device.left.is_some() || device.right.is_some() || device.case.is_some())
        {
            let parts = [("L", device.left), ("R", device.right), ("盒", device.case)]
                .into_iter()
                .filter_map(|(label, reading)| reading.map(|b| format!("{label} {}", battery_text(b))))
                .collect::<Vec<_>>()
                .join(" · ");
            if !device.online {
                format!("{parts} · 已离线")
            } else {
                parts
            }
        } else {
            let kind = match device.kind {
                DeviceKind::Mouse => "鼠标",
                DeviceKind::Keyboard => "键盘",
                DeviceKind::Headset => "耳机",
                DeviceKind::Controller => "手柄",
                DeviceKind::Earbuds => "真无线",
                DeviceKind::Unknown => "外设",
            };
            let transport = match device.transport {
                DeviceTransport::Bluetooth => "蓝牙",
                DeviceTransport::BluetoothLe => "BLE",
                DeviceTransport::UsbReceiver => "2.4G",
            };
            if !device.online {
                format!("{kind} · {transport} · 已离线")
            } else if charging {
                format!("{kind} · {transport} · 充电中")
            } else {
                format!("{kind} · {transport}")
            }
        };
        canvas.solid_round_rect(rounded(card, 10.0), palette.chip)?;
        draw_battery_ring(canvas, card.left + 23.0, (top + card.bottom) / 2.0,
            device.kind, battery.map(|b| b.percent), charging, if device.online { 1.0 } else { 0.42 }, state, palette)?;
        canvas.label_left(&device.name, rect(left, top + 10.0, right - 54.0, top + 32.0), 12.0, ink)?;
        canvas.label_right(&value, rect(right - 52.0, top + 10.0, right, top + 32.0), 11.0, value_color)?;
        canvas.label_left_regular(&detail, rect(left, top + 32.0, right, card.bottom - 7.0), 10.5, palette.muted)?;
    }
    Ok(())
}

fn plugin_card(layout: &Layout) -> D2D_RECT_F {
    rect(layout.content.left, layout.content.top + 131.0, layout.content.right, layout.content.bottom)
}

fn draw_audio(canvas: &Canvas, state: &IslandState, layout: &Layout, palette: &Palette) -> Result<()> {
    for column in &layout.columns {
        draw_column(canvas, state, column, palette)?;
    }
    if state.plugin_cards.is_empty() {
        return Ok(());
    }
    let row = plugin_card(layout);
    primitives::draw_soft_card(canvas, row, palette)?;
    let start = state.plugin_page * 2;
    let count = state.plugin_cards.len().saturating_sub(start).clamp(1, 2);
    let next = (state.plugin_cards.len() > 2).then(|| card_next(row));
    let right = next.map_or(row.right, |area| area.left) - 8.0;
    let width = (right - row.left - 8.0) / count as f32;
    for (i, card) in state.plugin_cards.iter().skip(start).take(2).enumerate() {
        let x = row.left + 9.0 + i as f32 * width;
        let end = x + width - 8.0;
        let title = card.badge.as_ref().map_or_else(|| card.title.clone(), |badge| format!("{} · {badge}", card.title));
        let color = card.accent_rgb.map_or(palette.accent, |[r, g, b]| rgb(r, g, b));
        canvas.label_left(&title, rect(x, row.top + 6.0, end, row.top + 23.0), 11.0, palette.ink)?;
        canvas.label_left_regular(&card.body, rect(x, row.top + 23.0, end, row.top + 40.0), 10.0, palette.muted)?;
        if let Some(progress) = card.progress {
            draw_level(canvas, rect(x, row.bottom - 9.0, end, row.bottom - 5.0), progress.clamp(0.0, 1.0), palette.track, color)?;
        }
    }
    if let Some(next) = next {
        chip(canvas, state, palette, next, "›", IslandHit::NextPluginPage, false)?;
    }
    Ok(())
}

// 通知从卡片底部向上排布。绘制和命中必须使用同一批可见通知。
fn notice_rows<'a>(
    card: D2D_RECT_F,
    state: &'a IslandState,
    tier: Option<LayoutTier>,
) -> impl Iterator<Item = (D2D_RECT_F, slot_surfaces::RecentNotice<'a>)> {
    let limit = if tier == Some(LayoutTier::Standard) { 2 } else { 3 };
    let mut notices = slot_surfaces::recent_notices(state).take(limit);
    let visible = [notices.next(), notices.next(), notices.next()];
    let count = visible.iter().flatten().count();
    visible.into_iter().flatten().enumerate().map(move |(index, notice)| {
        let row = if tier.is_some() {
            let y = card.bottom - 8.0 - (count - index) as f32 * 27.0;
            rect(card.left + 12.0, y, card.right - 12.0, y + 23.0)
        } else {
            let y = card.top + 23.0 + index as f32 * 20.0;
            rect(card.left + 6.0, y, card.right - 6.0, (y + 19.0).min(card.bottom))
        };
        (row, notice)
    })
}

fn recent_notice_hit(
    card: D2D_RECT_F, state: &IslandState, tier: Option<LayoutTier>, x: f32, y: f32,
) -> Option<IslandHit> {
    notice_rows(card, state, tier)
        .find_map(|(row, notice)| contains(row, x, y).then(|| notice.hit()))
}

fn panel_back(layout: &Layout) -> D2D_RECT_F {
    let a = layout.content;
    rect(a.left, a.top, a.left + 66.0, a.top + 24.0)
}

fn draw_notice_detail(
    canvas: &Canvas, state: &IslandState, layout: &Layout, palette: &Palette, notice: &IslandToast,
) -> Result<()> {
    let back = panel_back(layout);
    chip(canvas, state, palette, back, "‹ 返回", IslandHit::BackToPanel, false)?;
    let a = layout.content;
    let card = rect(a.left, back.bottom + 8.0, a.right, a.bottom - 4.0);
    canvas.solid_round_rect(rounded(card, 12.0), palette.chip)?;
    let right = card.right - 12.0;
    let left = card.left + 12.0;
    canvas.label_left(&notice.title, rect(left, card.top + 6.0, right, card.top + 28.0), 14.0, palette.ink)?;
    if !notice.detail.is_empty() {
        canvas.paragraph(&notice.detail, rect(left, card.top + 34.0, right, card.bottom - 10.0), 12.0, palette.ink80)?;
    }
    Ok(())
}

fn draw_otp_banner(
    canvas: &Canvas,
    state: &IslandState,
    area: D2D_RECT_F,
    compact_font: f32,
    palette: &Palette,
) -> Result<()> {
    let now = Instant::now();
    let Some((alert, deadline)) = state.otp.as_ref().filter(|(_, deadline)| now < *deadline) else {
        return Ok(());
    };
    let y = (area.top + area.bottom) / 2.0 - 1.0;
    // 优先展示可读的服务商/发件人名称（如 GitHub、Apple），而不是原始 IMAP 服务器地址
    let sender_label = if !alert.sender.is_empty() {
        alert.sender.as_str()
    } else if !alert.account_label.is_empty() {
        alert.account_label.as_str()
    } else if !alert.source.is_empty() {
        alert.source.as_str()
    } else {
        "验证码"
    };
    let badge_font = (compact_font - 1.5).clamp(9.0, 12.5);
    let button_font = (compact_font - 1.0).clamp(9.5, 13.0);
    let badge_w = ((area.right - area.left) * 0.28).clamp(54.0, 74.0);
    let badge = rect(area.left, y - 9.0, area.left + badge_w, y + 9.0);
    canvas.solid_round_rect(rounded(badge, 5.0), with_alpha(palette.emerald, 0.18))?;
    canvas.label(sender_label, badge, badge_font, palette.emerald)?;
    let copy = rect(area.right - 48.0, y - 11.0, area.right, y + 11.0);
    let hovered = state.hovered_hit == Some(IslandHit::CopyOtp);
    canvas.solid_round_rect(
        rounded(copy, 11.0),
        if hovered { rgb(0x05, 0x96, 0x69) } else { rgb(0x10, 0xb9, 0x81) },
    )?;
    canvas.label("复制", copy, button_font, rgb(255, 255, 255))?;
    canvas.label(
        &alert.code,
        rect(badge.right + 6.0, area.top, copy.left - 6.0, area.bottom - 2.0),
        compact_font,
        palette.ink,
    )?;

    // 底部 2px 剩余有效期倒计时进度条
    let total = alert.expires_secs.max(1) as f32;
    let remaining = deadline.saturating_duration_since(now).as_secs_f32();
    let ratio = (remaining / total).clamp(0.0, 1.0);
    let bar_left = area.left + 2.0;
    let bar_right = area.right - 2.0;
    let bar_y = area.bottom - 3.0;
    if bar_right > bar_left {
        let track = rect(bar_left, bar_y, bar_right, bar_y + 2.0);
        canvas.solid_round_rect(rounded(track, 1.0), with_alpha(palette.emerald, 0.16))?;
        let fill_w = (bar_right - bar_left) * ratio;
        if fill_w >= 2.0 {
            let fill = rect(bar_left, bar_y, bar_left + fill_w, bar_y + 2.0);
            canvas.solid_round_rect(rounded(fill, 1.0), with_alpha(palette.emerald, 0.85))?;
        }
    }
    Ok(())
}

fn draw_recent_notices(
    tier: Option<LayoutTier>,
    canvas: &Canvas, state: &IslandState, card: D2D_RECT_F, palette: &Palette,
) -> Result<()> {
    let top = card.top + if tier.is_some() { 11.0 } else { 4.0 };
    let header = rect(card.left + 12.0, top, card.right - 12.0, top + 18.0);
    canvas.label_left("最近通知", header, 11.0, palette.ink)?;
    canvas.label_right("已滤噪音", header, 9.5, palette.muted)?;
    let mut notices = notice_rows(card, state, tier).peekable();
    if notices.peek().is_none() {
        canvas.label_left("暂无通知", rect(card.left + 12.0, card.top + 24.0, card.right - 12.0, card.bottom), 11.0, palette.muted)?;
    }
    for (i, (row, notice)) in notices.enumerate() {
        if row.bottom <= row.top {
            break;
        }
        slot_surfaces::draw_notice(canvas, state, palette, row, i, notice)?;
    }
    Ok(())
}

fn workspace_actions(layout: &Layout, state: &IslandState) -> Vec<MonitorAction> {
    use lumi_core::event::{WorkspaceAction, WorkspaceOperation::*};

    let area = layout.content;
    let top = area.top;
    let modern = layout.navigation.is_some();
    let split_view = modern && layout.tier != LayoutTier::Standard;
    let clipboard = state.workspace_clipboard;
    let preview = &state.workspace;
    let operate = |operation| IslandHit::WorkspaceAction(WorkspaceAction {
        revision: preview.revision, operation,
    });
    let mut actions = Vec::new();
    let mut push = |bounds, label: Cow<'static, str>, hit, active| {
        actions.push(MonitorAction { bounds, label, hit, active });
    };

    if !split_view {
        let seg = primitives::SegmentedControl::new(area.left, top, &["置物架", "剪贴板"]);
        for ((tab, label), (_, b)) in [(false, "置物架"), (true, "剪贴板")].into_iter().zip(seg.items) {
            push(b, label.into(), IslandHit::WorkspaceTab(tab), tab == clipboard);
        }
        if clipboard {
            push(rect(area.right - 48.0, top, area.right, top + 24.0), "管理".into(), IslandHit::OpenClipboardHistory, false);
        }
        let clear = if clipboard {
            preview.clipboard_has_unpinned.then_some(ClearClipboard)
        } else {
            (!preview.files.is_empty()).then_some(ClearShelf)
        };
        if let Some(operation) = clear {
            let right = area.right - if clipboard { 53.0 } else { 0.0 };
            push(rect(right - 58.0, top, right, top + 24.0), if clipboard { "清未固定" } else { "清空" }.into(), operate(operation), false);
        }
        if clipboard {
            for (index, entry) in preview.clipboard.iter().enumerate() {
                let y = top + 32.0 + index as f32 * 27.0;
                if y + 24.0 > area.bottom {
                    break;
                }
                let right = area.right - 4.0;
                let time = entry.copied_at.and_then(|time| chrono::DateTime::from_timestamp(time, 0))
                    .map(|time| time.with_timezone(&chrono::Local).format("%H:%M").to_string());
                push(rect(area.left, y, right - 50.0, y + 24.0), time.unwrap_or_default().into(), operate(CopyText(index)), false);
                push(rect(right - 46.0, y, right - 24.0, y + 24.0), "".into(), operate(PinText(index)), entry.pinned);
                push(rect(right - 22.0, y, right, y + 24.0), "×".into(), operate(RemoveText(index)), false);
            }
        } else {
            // 标准档：74×74px 悬浮正方形置物架方块
            let tile = 74.0;
            let gap = 10.0;
            let tile_y = top + ((area.bottom - top - 28.0 - tile) * 0.5 + 28.0).max(32.0);
            for index in 0..preview.files.len() {
                let left = area.left + 4.0 + index as f32 * (tile + gap);
                if left + tile > area.right {
                    break;
                }
                push(rect(left, tile_y, left + tile, tile_y + tile), "".into(), operate(OpenFile(index)), false);
                push(rect(left + tile - 14.0, tile_y - 4.0, left + tile + 4.0, tile_y + 14.0), "×".into(), operate(RemoveFile(index)), false);
            }
        }
        return actions;
    }

    // 大 / 特大档：上横排 66×66px 悬浮置物架 + 下全宽无边框剪贴板列表
    if !preview.files.is_empty() {
        push(rect(area.right - 44.0, top, area.right, top + 18.0), "清空".into(), operate(ClearShelf), false);
    }
    let tile = 66.0;
    let gap = 10.0;
    let tile_y = top + 24.0;
    for index in 0..preview.files.len() {
        let left = area.left + 4.0 + index as f32 * (tile + gap);
        if left + tile > area.right {
            break;
        }
        push(rect(left, tile_y, left + tile, tile_y + tile), "".into(), operate(OpenFile(index)), false);
        push(rect(left + tile - 14.0, tile_y - 4.0, left + tile + 4.0, tile_y + 14.0), "×".into(), operate(RemoveFile(index)), false);
    }

    let clip_head_y = tile_y + tile + 12.0;
    if layout.tier == LayoutTier::ExtraLarge {
        push(rect(area.right - 130.0, clip_head_y, area.right, clip_head_y + 20.0), "搜索剪贴板…".into(), IslandHit::OpenClipboardHistory, false);
    } else if preview.clipboard_has_unpinned {
        push(rect(area.right - 56.0, clip_head_y, area.right, clip_head_y + 20.0), "清未固定".into(), operate(ClearClipboard), false);
    }
    let list_top = clip_head_y + 24.0;
    for (index, entry) in preview.clipboard.iter().enumerate() {
        let y = list_top + index as f32 * if layout.tier == LayoutTier::Large { 38.0 } else { 27.0 };
        if y + 24.0 > area.bottom {
            break;
        }
        let right = area.right - 4.0;
        let time = entry.copied_at.and_then(|time| chrono::DateTime::from_timestamp(time, 0))
            .map(|time| time.with_timezone(&chrono::Local).format("%H:%M").to_string());
        push(rect(area.left, y, right - 50.0, y + 24.0), time.unwrap_or_default().into(), operate(CopyText(index)), false);
        push(rect(right - 46.0, y, right - 24.0, y + 24.0), "".into(), operate(PinText(index)), entry.pinned);
        push(rect(right - 22.0, y, right, y + 24.0), "×".into(), operate(RemoveText(index)), false);
    }
    actions
}

fn workspace_hit(layout: &Layout, state: &IslandState, x: f32, y: f32) -> Option<IslandHit> {
    workspace_actions(layout, state).into_iter().rev()
        .find_map(|action| contains(action.bounds, x, y).then_some(action.hit))
}

fn draw_pin_icon(canvas: &Canvas, bounds: D2D_RECT_F, pinned: bool, ink: D2D1_COLOR_F) -> Result<()> {
    let cx = (bounds.left + bounds.right) * 0.5;
    let cy = (bounds.top + bounds.bottom) * 0.5;
    if pinned {
        canvas.fill_circle(D2D_POINT_2F { x: cx, y: cy - 2.0 }, 3.4, ink)?;
    } else {
        canvas.stroke_circle(D2D_POINT_2F { x: cx, y: cy - 2.0 }, 3.2, 1.35, ink)?;
    }
    canvas.stroke_polyline(&[(cx, cy + 1.2), (cx, cy + 5.5)], 1.4, ink)
}

fn draw_workspace(canvas: &Canvas, state: &IslandState, layout: &Layout, palette: &Palette) -> Result<()> {
    use lumi_core::event::WorkspaceOperation::*;

    let area = layout.content;
    let modern = layout.navigation.is_some();
    let split_view = modern && layout.tier != LayoutTier::Standard;

    if !split_view {
        let seg = primitives::SegmentedControl::new(area.left, area.top, &["置物架", "剪贴板"]);
        let active = usize::from(state.workspace_clipboard);
        let hovered = match state.hovered_hit {
            Some(IslandHit::WorkspaceTab(false)) => Some(0),
            Some(IslandHit::WorkspaceTab(true)) => Some(1),
            _ => None,
        };
        seg.draw(canvas, active, active as f32, hovered, palette)?;
    } else {
        canvas.label_left(
            "置物架 · 悬浮暂存",
            rect(area.left + 4.0, area.top, area.right - 56.0, area.top + 18.0),
            10.5,
            palette.ink80,
        )?;
        let clip_head_y = area.top + 24.0 + 66.0 + 12.0;
        canvas.label_left(
            "剪贴板历史",
            rect(area.left + 4.0, clip_head_y, area.right - 140.0, clip_head_y + 20.0),
            10.5,
            palette.ink80,
        )?;
    }

    for action in workspace_actions(layout, state) {
        if matches!(action.hit, IslandHit::WorkspaceTab(_)) {
            continue;
        }
        let b = action.bounds;
        let hover = state.hovered_hit.as_ref() == Some(&action.hit);
        let operation = match &action.hit {
            IslandHit::WorkspaceAction(action) => Some(&action.operation),
            _ => None,
        };
        match operation {
            Some(OpenFile(index)) => {
                let name = &state.workspace.files[*index];
                let lift = if hover { -3.0 } else { 0.0 };
                let tile = rect(b.left, b.top + lift, b.right, b.bottom + lift);
                let extension: String = std::path::Path::new(name)
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .unwrap_or("FILE")
                    .chars()
                    .take(4)
                    .collect::<String>()
                    .to_uppercase();
                // 悬浮正方形置物架方块：柔和投影 + 线性渐变 + 顶部 1px 高光
                let shadow = rect(tile.left + 1.0, tile.top + 4.0, tile.right - 1.0, tile.bottom + 5.0);
                canvas.solid_round_rect(
                    rounded(shadow, primitives::CARD_RADIUS),
                    rgba(0.0, 0.0, 0.0, if state.light_mode { 0.08 } else { 0.34 }),
                )?;
                canvas.linear_round_rect(
                    rounded(tile, primitives::CARD_RADIUS),
                    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: D2D_POINT_2F { x: tile.left, y: tile.top },
                        endPoint: D2D_POINT_2F { x: tile.left, y: tile.bottom },
                    },
                    &[
                        D2D1_GRADIENT_STOP { position: 0.0, color: palette.shelf_tile_top },
                        D2D1_GRADIENT_STOP { position: 1.0, color: palette.shelf_tile_bottom },
                    ],
                )?;
                canvas.stroke_round_rect(
                    rounded(tile, primitives::CARD_RADIUS),
                    palette.dock_pill_highlight,
                    0.8,
                )?;
                let cx = (tile.left + tile.right) * 0.5;
                let badge = rect(cx - 18.0, tile.top + 14.0, cx + 18.0, tile.top + 32.0);
                canvas.solid_round_rect(rounded(badge, 6.0), recent_extension_color(&extension))?;
                canvas.label(&extension, badge, 9.5, rgb(255, 255, 255))?;
                canvas.label(
                    name,
                    rect(tile.left + 5.0, tile.bottom - 24.0, tile.right - 5.0, tile.bottom - 6.0),
                    9.5,
                    palette.ink80,
                )?;
            }
            Some(RemoveFile(_)) => {
                if hover {
                    let r = (b.bottom - b.top) * 0.5;
                    canvas.solid_round_rect(rounded(b, r), palette.rose)?;
                    canvas.label("×", b, 10.0, rgb(255, 255, 255))?;
                }
            }
            Some(CopyText(index)) => {
                let text_right = if action.label.is_empty() { b.right - 8.0 } else { b.right - 42.0 };
                primitives::draw_list_row(canvas, b, false, hover, palette)?;
                canvas.label_left_regular(
                    &state.workspace.clipboard[*index].text,
                    rect(b.left + 8.0, b.top, text_right, b.bottom),
                    11.0,
                    palette.ink,
                )?;
                canvas.label_right(&action.label, rect(text_right, b.top, b.right - 6.0, b.bottom), 9.5, palette.muted)?;
            }
            Some(PinText(_)) => {
                if hover {
                    canvas.solid_round_rect(rounded(b, 8.0), palette.surface_2)?;
                }
                let ink = if action.active { palette.amber } else { palette.muted };
                draw_pin_icon(canvas, b, action.active, ink)?;
            }
            Some(RemoveText(_)) => {
                if hover {
                    canvas.solid_round_rect(rounded(b, 8.0), palette.surface_2)?;
                }
                canvas.label("×", b, 11.0, if hover { palette.ink } else { palette.muted })?;
            }
            _ => {
                if action.hit == IslandHit::OpenClipboardHistory && split_view {
                    canvas.solid_round_rect(
                        rounded(b, 10.0),
                        if hover { palette.surface_2 } else { palette.surface_1 },
                    )?;
                    canvas.label_left_regular(&action.label, rect(b.left + 10.0, b.top, b.right - 8.0, b.bottom), 10.0, palette.muted)?;
                } else {
                    chip(canvas, state, palette, b, &action.label, action.hit, action.active)?;
                }
            }
        }
    }
    if split_view {
        if state.workspace.files.is_empty() {
            canvas.label_left_regular(
                "将文件拖到灵动岛即可暂存",
                rect(area.left + 6.0, area.top + 38.0, area.right, area.top + 72.0),
                11.0,
                palette.muted,
            )?;
        }
        if !state.workspace.clipboard_enabled || state.workspace.clipboard.is_empty() {
            let msg = if !state.workspace.clipboard_enabled { "剪贴板历史已关闭" } else { "暂无剪贴板记录" };
            let y = area.top + 24.0 + 66.0 + 42.0;
            canvas.label(msg, rect(area.left, y, area.right, area.bottom), 11.5, palette.muted)?;
        }
    } else {
        let empty = match state.workspace_clipboard {
            true if !state.workspace.clipboard_enabled => Some("剪贴板历史已关闭"),
            true if state.workspace.clipboard.is_empty() => Some("暂无剪贴板记录"),
            false if state.workspace.files.is_empty() => Some("将文件拖到灵动岛"),
            _ => None,
        };
        if let Some(message) = empty {
            canvas.label(message, rect(area.left, area.top + 30.0, area.right, area.bottom), 12.0, palette.muted)?;
        }
    }
    if state.shelf_drop_reaction && (!state.workspace_clipboard || split_view) {
        let x = (area.left + area.right) * 0.5;
        let y = area.top + 23.0;
        let bounce = (state.robot.pose.body_stretch_y - 1.0) * 16.0;
        let scale = (state.robot.pose.body_stretch_y * 0.82).clamp(0.62, 1.02);
        canvas.with_jelly_transform(x, y - bounce, scale, scale, 0.0, 0.0, || {
            draw_robot(canvas, x, y - bounce, state, palette)
        })?;
        stars(canvas, x, y - bounce, state)?;
    }
    Ok(())
}

fn recent_extension_color(ext: &str) -> D2D1_COLOR_F {
    match ext {
        "RS" => rgb(234, 88, 12),
        "UI" | "SLIN" | "SLINT" | "TS" | "TSX" | "JS" => rgb(37, 99, 235),
        "RAW" | "PNG" | "JPG" | "JPEG" | "WEBP" => rgb(217, 119, 6),
        "PDF" => rgb(220, 38, 38),
        "MD" | "TXT" | "DOC" | "DOCX" => rgb(8, 145, 178),
        "TOML" | "JSON" | "YAML" | "YML" => rgb(147, 51, 234),
        _ => rgb(100, 116, 139),
    }
}

fn draw_progress(
    canvas: &Canvas,
    modern: bool,
    track: D2D_RECT_F,
    state: &IslandState,
    palette: &Palette,
) -> Result<()> {
    let now = Instant::now();
    let (position, duration) = state
        .progress_position(now, is_playing(state))
        .unwrap_or_else(|| {
            (
                state.local_elapsed_secs(now),
                state.last_lyric_timestamp().map_or(0.0, f64::from),
            )
        });
    if duration <= 0.0 && state.island_icon_nav {
        return Ok(());
    }
    let fill = if duration > 0.0 {
        (position / duration).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    draw_level(canvas, track, fill, palette.track, palette.ink)?;
    if modern || state.is_scrubbing() || matches!(state.hovered_hit, Some(IslandHit::SeekBar { .. })) {
        let x = track.left + fill * (track.right - track.left);
        let y = (track.top + track.bottom) / 2.0;
        let radius = if modern { 6.0 } else { 4.5 };
        canvas.solid_round_rect(
            rounded(rect(x - radius, y - radius, x + radius, y + radius), radius),
            palette.ink,
        )?;
    }
    let timestamps = rect(
        track.left,
        track.bottom + 2.0,
        track.right,
        track.bottom + 17.0,
    );
    let format_time = |seconds: f64| {
        let seconds = seconds as u64;
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    };
    canvas.label_left_regular(&format_time(position), timestamps, 10.5, palette.muted)?;
    canvas.label_right(
        &format!("-{}", format_time((duration - position).max(0.0).ceil())),
        timestamps,
        10.5,
        palette.muted,
    )
}

fn draw_level(
    canvas: &Canvas,
    track: D2D_RECT_F,
    fraction: f32,
    background: D2D1_COLOR_F,
    ink: D2D1_COLOR_F,
) -> Result<()> {
    let radius = (track.bottom - track.top) / 2.0;
    canvas.solid_round_rect(rounded(track, radius), background)?;
    if fraction > 0.0 {
        let right = track.left + (track.right - track.left) * fraction;
        canvas.solid_round_rect(
            rounded(
                D2D_RECT_F { right, ..track },
                radius.min((right - track.left) / 2.0),
            ),
            ink,
        )?;
    }
    Ok(())
}

fn draw_lyrics(
    canvas: &Canvas,
    area: D2D_RECT_F,
    state: &IslandState,
    tier: LayoutTier,
    palette: &Palette,
) -> Result<()> {
    let radius = match tier {
        LayoutTier::Standard => 1,
        LayoutTier::Large => 2,
        LayoutTier::ExtraLarge => 3,
    };
    let lines = state.panel_lyrics_window(radius);
    let cy = (area.top + area.bottom) * 0.5;
    if lines.is_empty() {
        return canvas.label_left_regular(
            "暂无歌词",
            rect(area.left, cy - 10.0, area.right, cy + 10.0),
            11.5,
            palette.status_text,
        );
    }
    let (progress, _, _) = state.lyric_transition();
    let shift = if progress < 1.0 { (1.0 - progress) * 18.0 } else { 0.0 };
    let line_step = if state.island_icon_nav { 19.0 } else { 22.0 };
    canvas.with_clip(area, || {
        for (delta, text) in lines {
            let abs = delta.unsigned_abs();
            // 上下渐隐遮罩等效透明度：中心高亮，向边缘逐级淡出。
            let alpha = match (radius, abs) {
                (_, 0) => 1.0,
                _ if state.island_icon_nav => 0.45,
                (1, 1) => 0.42,
                (2, 1) => 0.50,
                (2, _) => 0.20,
                (_, 1) => 0.54,
                (_, 2) => 0.30,
                _ => 0.14,
            };
            let y = cy + delta as f32 * line_step + shift;
            let row = rect(area.left, y - 11.0, area.right, y + 11.0);
            if delta == 0 {
                canvas.label_left(text, row, 13.5, with_alpha(palette.ink, alpha))?;
            } else {
                canvas.label_left_regular(text, row, 11.0, with_alpha(palette.ink, alpha))?;
            }
        }
        Ok(())
    })
}

fn output_device(state: &IslandState) -> Option<&AudioEndpoint> {
    state
        .devices(AudioFlow::Render)
        .iter()
        .find(|device| device.is_default)
}

fn music_volume_state(state: &IslandState) -> Option<(f32, bool)> {
    if let Some((percent, muted)) = state.media.as_ref().and_then(|media| media.volume) {
        return Some(((percent.min(100) as f32) / 100.0, muted));
    }
    output_device(state).map(|device| (device.volume.clamp(0.0, 1.0), device.muted))
}

fn speaker_chip(
    canvas: &Canvas,
    bounds: D2D_RECT_F,
    state: &IslandState,
    palette: &Palette,
) -> Result<()> {
    let volume = music_volume_state(state);
    let muted = volume.is_some_and(|(_, muted)| muted);
    let hovered = state.hovered_hit == Some(IslandHit::ToggleOutputMute);
    let ink = if volume.is_some_and(|(_, muted)| !muted) {
        palette.ink
    } else {
        palette.muted
    };
    canvas.solid_round_rect(rounded(bounds, 14.0), palette.chip_fill(hovered))?;
    let x = (bounds.left + bounds.right) / 2.0;
    let y = (bounds.top + bounds.bottom) / 2.0;
    let points = [
        (-6.0, -2.0),
        (-3.5, -2.0),
        (0.0, -5.0),
        (0.0, 5.0),
        (-3.5, 2.0),
        (-6.0, 2.0),
    ]
    .map(|(dx, dy)| D2D_POINT_2F {
        x: x + dx,
        y: y + dy,
    });
    canvas.fill_polygon(&points, ink)?;
    if muted {
        canvas.label("×", rect(x + 0.5, y - 7.0, x + 8.5, y + 7.0), 11.0, ink)
    } else {
        canvas.solid_round_rects(
            [
                rounded(rect(x + 1.5, y - 2.0, x + 3.0, y + 2.0), 0.75),
                rounded(rect(x + 4.0, y - 3.5, x + 5.5, y + 3.5), 0.75),
            ],
            ink,
        )
    }
}

fn player_badge_info(source_app: &str) -> (String, D2D1_COLOR_F) {
    let lower = source_app.to_ascii_lowercase();
    if lower.contains("cloudmusic") || lower.contains("netease") {
        ("网易云音乐".into(), rgb(0xe1, 0x1d, 0x48))
    } else if lower.contains("qqmusic") {
        ("QQ音乐".into(), rgb(0x10, 0xb9, 0x81))
    } else if lower.contains("soda") || lower.contains("qishui") {
        ("汽水音乐".into(), rgb(0x06, 0xb6, 0xd4))
    } else if lower.contains("kugou") {
        ("酷狗音乐".into(), rgb(0x3b, 0x82, 0xf6))
    } else if lower.contains("kuwo") {
        ("酷我音乐".into(), rgb(0xf5, 0x9e, 0x0b))
    } else if lower.contains("applemusic") {
        ("Apple Music".into(), rgb(0xf4, 0x3f, 0x5e))
    } else if lower.contains("spotify") {
        ("Spotify".into(), rgb(0x22, 0xc5, 0x5e))
    } else {
        let name = source_app.split('!').next().unwrap_or(source_app).trim_end_matches(".exe");
        (name.into(), rgb(0x38, 0xbd, 0xf8))
    }
}

fn draw_skip_icon(canvas: &Canvas, bounds: D2D_RECT_F, next: bool, ink: D2D1_COLOR_F) -> Result<()> {
    let cx = (bounds.left + bounds.right) / 2.0;
    let cy = (bounds.top + bounds.bottom) / 2.0;
    if next {
        canvas.fill_polygon(
            &[
                D2D_POINT_2F { x: cx - 5.5, y: cy - 5.5 },
                D2D_POINT_2F { x: cx + 2.5, y: cy },
                D2D_POINT_2F { x: cx - 5.5, y: cy + 5.5 },
            ],
            ink,
        )?;
        canvas.solid_round_rect(rounded(rect(cx + 3.5, cy - 5.5, cx + 5.7, cy + 5.5), 1.0), ink)
    } else {
        canvas.fill_polygon(
            &[
                D2D_POINT_2F { x: cx + 5.5, y: cy - 5.5 },
                D2D_POINT_2F { x: cx - 2.5, y: cy },
                D2D_POINT_2F { x: cx + 5.5, y: cy + 5.5 },
            ],
            ink,
        )?;
        canvas.solid_round_rect(rounded(rect(cx - 5.7, cy - 5.5, cx - 3.5, cy + 5.5), 1.0), ink)
    }
}

fn quick_transport(right: f32, y: f32) -> [D2D_RECT_F; 3] {
    std::array::from_fn(|index| {
        let x = right - 14.0 - (2 - index) as f32 * 35.0;
        rect(x - 14.0, y - 14.0, x + 14.0, y + 14.0)
    })
}

fn draw_transport(
    canvas: &Canvas, buttons: [D2D_RECT_F; 3], state: &IslandState, palette: &Palette,
) -> Result<()> {
    let media = state.media.as_ref();
    let playing = is_playing(state);
    for (index, (bounds, hit)) in buttons.into_iter().zip(MEDIA_HITS).enumerate() {
        let hovered = state.hovered_hit.as_ref() == Some(&hit);
        if index == 1 {
            let bg = if media.is_some() { palette.btn_bg } else { palette.chip_fill(hovered) };
            let fg = if media.is_some() { palette.btn_fg } else { palette.muted };
            canvas.solid_round_rect(rounded(bounds, (bounds.bottom - bounds.top) * 0.5), bg)?;
            if playing {
                let x = (bounds.left + bounds.right - 10.0) / 2.0;
                pause_bars(canvas, x, (bounds.top + bounds.bottom) / 2.0, 3.5, 12.0, fg)?;
            } else {
                let cx = (bounds.left + bounds.right) / 2.0 + 1.0;
                let cy = (bounds.top + bounds.bottom) / 2.0;
                canvas.fill_polygon(
                    &[
                        D2D_POINT_2F { x: cx - 4.5, y: cy - 5.5 },
                        D2D_POINT_2F { x: cx + 5.5, y: cy },
                        D2D_POINT_2F { x: cx - 4.5, y: cy + 5.5 },
                    ],
                    fg,
                )?;
            }
        } else {
            if hovered {
                canvas.solid_round_rect(rounded(bounds, 14.0), palette.chip_fill(true))?;
            }
            let ink = if media.is_some() { palette.ink80 } else { palette.muted };
            draw_skip_icon(canvas, bounds, index == 2, ink)?;
        }
    }

    Ok(())
}

fn draw_media(
    canvas: &Canvas,
    state: &IslandState,
    config: &Island,
    layout: &Layout,
    palette: &Palette,
) -> Result<()> {
    let media = state.media.as_ref();
    let area = layout.content;
    let modern = layout.navigation.is_some();
    let is_std = layout.tier == LayoutTier::Standard;
    let is_xl = layout.tier == LayoutTier::ExtraLarge;
    let split = if modern && !is_std {
        area.left + (area.right - area.left) * 0.42
    } else {
        Layout::media_split(area)
    };
    let cover_size = if !modern {
        48.0
    } else if is_std {
        54.0
    } else if is_xl {
        116.0
    } else {
        92.0
    };
    let cover_top = if modern {
        layout.progress.top - cover_size - if is_std { 23.0 } else { 72.0 }
    } else {
        area.top + 6.0
    };
    let cover = rect(layout.progress.left, cover_top, layout.progress.left + cover_size, cover_top + cover_size);
    album_cover(modern, canvas, cover, if is_std { 13.0 } else { 16.0 }, state)?;

    let title = media.map_or("暂无媒体", |media| media.title.as_str());
    let artist = media.map_or("", |media| media.artist.as_str());
    let has_player = media.is_some_and(|media| !media.source_app.is_empty());
    if !modern || is_std {
        let text_left = cover.right + 12.0;
        canvas.label_left(
            title,
            rect(text_left, cover_top + 4.0, split - 14.0, cover_top + 24.0),
            14.0,
            palette.ink,
        )?;
        canvas.label_left_regular(
            artist,
            rect(
                text_left,
                cover_top + 28.0,
                if has_player { layout.player.left - 5.0 } else { split - 14.0 },
                cover_top + 48.0,
            ),
            11.0,
            palette.ink80,
        )?;
    } else {
        let meta_top = cover.bottom + 8.0;
        canvas.label_left(
            title,
            rect(cover.left, meta_top, split - 14.0, meta_top + 20.0),
            if is_xl { 15.5 } else { 14.0 },
            palette.ink,
        )?;
        canvas.label_left_regular(
            artist,
            rect(
                cover.left,
                meta_top + 21.0,
                if has_player { layout.player.left - 6.0 } else { split - 14.0 },
                meta_top + 38.0,
            ),
            11.5,
            palette.ink80,
        )?;
    }
    if let Some(media) = media.filter(|_| has_player) {
        let (name, dot_color) = player_badge_info(&media.source_app);
        let hovered = state.hovered_hit == Some(IslandHit::OpenPlayer);
        canvas.solid_round_rect(
            rounded(layout.player, 10.0),
            if hovered { palette.surface_hover } else { palette.surface_1 },
        )?;
        let dot_y = (layout.player.top + layout.player.bottom) / 2.0;
        canvas.solid_round_rect(
            rounded(rect(layout.player.left + 6.0, dot_y - 3.0, layout.player.left + 12.0, dot_y + 3.0), 3.0),
            dot_color,
        )?;
        canvas.label_left(
            &format!("{name} ↗"),
            rect(layout.player.left + 16.0, layout.player.top, layout.player.right - 4.0, layout.player.bottom),
            9.5,
            palette.ink80,
        )?;
    }
    draw_progress(canvas, modern, layout.progress, state, palette)?;
    if config.show_lyrics && state.show_panel_lyrics {
        let lyrics_bottom = if state.show_lyric_controls {
            layout.peek_lyrics.top - 6.0
        } else {
            layout.transport[0].top - 10.0
        };
        draw_lyrics(
            canvas,
            rect(split + 10.0, area.top + 4.0, area.right, lyrics_bottom),
            state,
            layout.tier,
            palette,
        )?;
    }
    if state.show_lyric_controls {
        let row = rect(area.left, layout.peek_lyrics.top - 2.0, area.right, layout.peek_lyrics.bottom + 2.0);
        canvas.solid_round_rect(rounded(row, 8.0), palette.surface_1)?;
        let buttons = layout.lyric_offset_buttons();
        canvas.label_left("歌词时间轴微调", rect(row.left + 10.0, row.top, buttons[0].left - 2.0, row.bottom), 10.5, palette.muted)?;
        canvas.label(&format!("{:+.1}s", state.lyric_offset_secs()), rect(buttons[0].right, row.top, buttons[1].left, row.bottom), 10.5, palette.accent)?;
        for ((bounds, delta), label) in buttons.into_iter().zip(LYRIC_OFFSETS).zip(["-0.5s", "+0.5s"]) {
            chip(canvas, state, palette, bounds, label, IslandHit::LyricOffset(delta), false)?;
        }
        chip(canvas, state, palette, layout.peek_lyrics, if config.show_lyrics && state.show_peek_lyrics { "岛上歌词：开" } else { "岛上歌词：关" }, IslandHit::TogglePeekLyrics, state.show_peek_lyrics)?;
    }
    let div_y = layout.transport[0].top - if modern { 13.0 } else { 6.0 };
    canvas.solid_round_rect(rounded(rect(area.left, div_y, area.right, div_y + 1.0), 0.5), palette.surface_1)?;
    draw_transport(canvas, layout.transport, state, palette)?;
    let lyric_active = state.show_lyric_controls || (modern && config.show_lyrics && state.show_panel_lyrics);
    let lyric_hover = state.hovered_hit == Some(IslandHit::TogglePanelLyrics);
    canvas.solid_round_rect(
        rounded(layout.lyrics, 8.0),
        if lyric_active { palette.accent_soft } else { palette.chip_fill(lyric_hover) },
    )?;
    canvas.label("词", layout.lyrics, 11.0, if lyric_active { palette.accent } else { palette.ink80 })?;
    if is_xl && config.show_lyrics && state.show_peek_lyrics {
        canvas.label_left_regular(
            "桌面歌词已开启",
            rect(layout.lyrics.right + 8.0, layout.lyrics.top, layout.transport[0].left - 8.0, layout.lyrics.bottom),
            10.5,
            palette.muted,
        )?;
    }
    speaker_chip(canvas, layout.volume, state, palette)?;
    if let Some(bar) = layout.volume_bar {
        let volume = music_volume_state(state);
        let vol = volume.map_or(0.0, |(level, muted)| if muted { 0.0 } else { level });
        let fill_ink = if volume.is_some() { palette.ink } else { palette.muted };
        draw_level(canvas, bar, vol, palette.track, fill_ink)?;
        if let Some((_, muted)) = volume {
            let hovered = matches!(state.hovered_hit, Some(IslandHit::SetOutputVolume { .. }));
            let tx = bar.left + (bar.right - bar.left) * vol;
            let ty = (bar.top + bar.bottom) * 0.5;
            canvas.fill_circle(D2D_POINT_2F { x: tx, y: ty }, if hovered { 5.5 } else { 4.5 }, palette.ink)?;
            if matches!(
                state.hovered_hit,
                Some(IslandHit::SetOutputVolume { .. } | IslandHit::ToggleOutputMute)
            ) {
                let text = if muted {
                    "静音".to_string()
                } else {
                    format!("{}%", (vol * 100.0).round() as u32)
                };
                canvas.label_right(
                    &text,
                    rect(layout.volume.left - 38.0, layout.volume.top, layout.volume.left - 6.0, layout.volume.bottom),
                    10.0,
                    palette.muted,
                )?;
            }
        }
    }
    Ok(())
}

fn draw_column(
    canvas: &Canvas,
    state: &IslandState,
    column: &Column,
    palette: &Palette,
) -> Result<()> {
    let (label, shortcut) = match column.flow {
        AudioFlow::Render => ("输出设备", &state.audio_shortcuts[0]),
        AudioFlow::Capture => ("输入设备", &state.audio_shortcuts[1]),
    };
    let pager = column.pager();
    let hint_right = pager.map_or(column.right, |bounds| bounds.left - 4.0) - 4.0;
    let label_right = (column.left + 56.0).min(hint_right);
    canvas.label_left_regular(
        label,
        rect(column.left + 4.0, column.top, label_right, column.top + 20.0),
        10.5,
        palette.muted,
    )?;
    if hint_right > label_right {
        canvas.label_right(
            shortcut,
            rect(label_right, column.top, hint_right, column.top + 20.0),
            10.5,
            palette.muted,
        )?;
    }
    if let Some(bounds) = pager {
        let hover = state.hovered_hit == Some(IslandHit::NextEndpointPage(column.flow));
        canvas.solid_round_rect(rounded(bounds, 6.0), palette.chip_fill(hover))?;
        canvas.label(
            &format!("{}/{} ›", column.page + 1, column.pages),
            bounds,
            10.0,
            palette.muted,
        )?;
    }
    if column.count == 0 {
        return canvas.label_left_regular("无可用设备", column.row(0), 11.0, palette.muted);
    }
    for (index, device) in column.visible(state).iter().enumerate() {
        let row = column.row(index);
        let hover = matches!(&state.hovered_hit, Some(IslandHit::SelectEndpoint { flow, device_id })
            if *flow == column.flow && device_id == &device.id);
        let background = if device.is_default {
            with_alpha(palette.accent, if hover { 0.29 } else { 0.22 })
        } else {
            palette.chip_fill(hover)
        };
        canvas.solid_round_rect(rounded(row, primitives::ROW_RADIUS), background)?;
        let bar_right = row.right - 10.0;
        let bar_left = bar_right - if column.large { 48.0 } else { 40.0 };
        let mut text_left = row.left + 8.0;
        if device.is_default {
            canvas.label_left(
                "✓",
                rect(text_left, row.top, text_left + 13.0, row.bottom),
                11.5,
                palette.accent,
            )?;
            text_left += 15.0;
        }
        canvas.label_left_regular(
            &device.display_name,
            rect(text_left, row.top, bar_left - 7.0, row.bottom),
            11.5,
            palette.ink,
        )?;
        let thickness = if column.large { 4.0 } else { 3.0 };
        let bar_top = (row.top + row.bottom - thickness) / 2.0;
        let track = rect(bar_left, bar_top, bar_right, bar_top + thickness);
        let level = if device.muted {
            0.0
        } else {
            device.volume.clamp(0.0, 1.0)
        };
        let ink = if device.is_default {
            palette.accent
        } else {
            palette.muted
        };
        draw_level(canvas, track, level, palette.track, ink)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_core::event::{MediaProgress, MediaSessionInfo};

    #[test]
    fn compact_battery_keeps_percent_before_long_device_name() {
        let mut state = IslandState::new(&Island::default());
        let detail = "Studio Wireless · Headphones Pro Max · 15%";
        state.show_toast(crate::IslandToast {
            title: "外设电量低".into(),
            detail: detail.into(),
            expires_at: Instant::now() + std::time::Duration::from_secs(3),
        });
        assert_eq!(
            toast_text(&state).as_deref(),
            Some("外设电量低 · 15% · Studio Wireless · Headphones Pro Max")
        );
        assert_eq!(state.toast.as_ref().unwrap().detail, detail);
        state.toast.as_mut().unwrap().title = "其他通知".into();
        assert_eq!(toast_text(&state).unwrap(), format!("其他通知 · {detail}"));
    }

    #[test]
    fn glass_notch_has_no_inner_rim_along_screen_edge() {
        use lumi_render::offscreen::OffscreenSurface;
        let cfg = Island {
            material_skin: "liquid_glass".into(),
            ..Island::default()
        };
        let mut state = IslandState::new(&cfg);
        state.set_light_mode(false, false);
        let surface = OffscreenSurface::new(144, 36).unwrap();
        let mut pixels = vec![0; 144 * 36 * 4];
        surface
            .draw_rgba(96, &mut pixels, |canvas| {
                draw_content(canvas, 144.0, 36.0, &state, &cfg)
            })
            .unwrap();
        // 刘海贴屏处应是一片连续底色，旧的胶囊高光会穿过这一带。
        for row in pixels.as_chunks::<{ 144 * 4 }>().0.iter().take(2) {
            assert!(row[40 * 4..104 * 4].iter().step_by(4).all(|&r| r < 35));
        }
    }

    fn device(flow: AudioFlow, id: &str) -> AudioEndpoint {
        AudioEndpoint {
            id: id.into(),
            raw_name: id.into(),
            display_name: id.into(),
            icon: None,
            flow,
            is_default: false,
            volume: 0.5,
            muted: false,
        }
    }

    const TEST_MONITOR: RECT = RECT {
        left: -1600,
        top: -200,
        right: 0,
        bottom: 700,
    };

    #[test]
    fn animation_frame_centers_notch_and_maps_hits_into_content() {
        let mut state = IslandState::new(&Island::default());
        state.set_mode(IslandMode::Expanded);
        for edge in [DockEdge::Top, DockEdge::Bottom] {
            state.set_dock(edge, "notch");
            let frame = IslandFrame::new(TEST_MONITOR, 96, &state);
            let center_x = frame.x + frame.width / 2.0;
            assert_eq!(
                frame.hit_test(center_x, frame.y + 12.0, &state),
                Some(IslandHit::ToggleExpand)
            );
            assert_eq!(frame.hit_test(frame.x - 1.0, frame.y + 12.0, &state), None);
            assert_eq!(frame.hit_test(center_x, frame.y + frame.height, &state), None);
        }
    }

    #[test]
    fn animation_frame_matches_docked_bounds_before_during_and_after_resizing() {
        for dpi in [96, 120, 144] {
            let scale = dpi as f32 / 96.0;
            for (edge, anchor) in [
                (DockEdge::Top, 0.0),
                (DockEdge::Top, 0.1),
                (DockEdge::Top, 0.5),
                (DockEdge::Top, 1.0),
                (DockEdge::Bottom, 0.9),
                (DockEdge::Left, 0.0),
                (DockEdge::Right, 1.0),
            ] {
                let mut state = IslandState::new(&Island::default());
                state.drag_move(edge, "notch", anchor, 0.0, true);
                state.advance(std::time::Duration::from_secs(2));

                let check_frame = |state: &IslandState| {
                    let surface = state.surface_bounds(TEST_MONITOR, dpi);
                    let bounds = state.compute_bounds(TEST_MONITOR, dpi);
                    let frame = IslandFrame::new(TEST_MONITOR, dpi, state);
                    let left = surface.left as f32 + frame.x * scale;
                    let top = surface.top as f32 + frame.y * scale;
                    for (actual, expected) in [
                        (left, bounds.left),
                        (top, bounds.top),
                        (left + frame.width * scale, bounds.right),
                        (top + frame.height * scale, bounds.bottom),
                    ] {
                        assert!(
                            (actual - expected as f32).abs() <= 1.0,
                            "{edge:?} at {anchor} and {dpi} DPI: {actual} != {expected}"
                        );
                    }
                };

                check_frame(&state);
                for mode in [IslandMode::Expanded, IslandMode::Idle] {
                    state.set_mode(mode);
                    assert!(state.is_size_animating());
                    check_frame(&state);
                    state.advance(std::time::Duration::from_millis(40));
                    assert!(state.is_size_animating());
                    check_frame(&state);
                    state.advance(std::time::Duration::from_secs(2));
                    assert!(!state.is_size_animating());
                    check_frame(&state);
                }
            }
        }
    }

    #[test]
    fn settings_button_keeps_its_hit_target_during_an_otp() {
        let mut state = IslandState::new(&Island::default());
        state.set_mode(IslandMode::Expanded);
        state.select_page(IslandPage::Mail);
        state.advance(std::time::Duration::from_secs(2));
        state.show_otp(lumi_core::event::OtpAlert {
            source: "test".into(),
            code: "123456".into(),
            subject: String::new(),
            sender: String::new(),
            expires_secs: 60,
            account_label: String::new(),
            uid: None,
        }, Instant::now());
        let (width, height) = state.current_size_dips();
        let (layout, x, y) = Layout::expanded_frame(width, height, &state);
        assert_eq!(
            hit_test(width, height, x + layout.settings.left + 2.0, y + layout.settings.top + 5.0, &state),
            Some(IslandHit::OpenSettings),
        );
        let copy = mailbox::MailLayout::new(layout.content, layout.tier).copy();
        assert_eq!(
            hit_test(width, height, x + copy.left + 8.0, y + copy.top + 8.0, &state),
            Some(IslandHit::CopyOtp),
        );
    }

    #[test]
    fn notice_detail_replaces_page_hits_but_keeps_tabs_and_dots() {
        let mut state = IslandState::new(&Island { island_icon_nav: false, ..Island::default() });
        state.set_mode(IslandMode::Expanded);
        state.select_page(IslandPage::Companion);
        state.advance(std::time::Duration::from_secs(2));
        state.show_toast(IslandToast {
            title: "系统通知".into(),
            detail: "收到新消息".into(),
            expires_at: Instant::now(),
        });
        let (width, height) = state.current_size_dips();
        let (layout, x, y) = Layout::expanded_frame(width, height, &state);
        let hit = |bounds: D2D_RECT_F, state: &IslandState| {
            hit_test(width, height, x + (bounds.left + bounds.right) / 2.0, y + (bounds.top + bounds.bottom) / 2.0, state)
        };
        let board = dashboard::Board::new(&layout, false);
        let row = notice_rows(board.notices, &state, None).next().unwrap().0;
        assert_eq!(hit(row, &state), Some(IslandHit::OpenNoticeDetail(0)));
        assert_ne!(hit(panel_back(&layout), &state), Some(IslandHit::BackToPanel));
        state.open_notice_detail(0);
        assert_eq!(hit(panel_back(&layout), &state), Some(IslandHit::BackToPanel));
        assert_eq!(hit(row, &state), None);
        assert_eq!(hit(layout.tabs[0], &state), Some(IslandHit::PanelPage(0)));
        assert_eq!(hit(layout.dots[1], &state), Some(IslandHit::PanelPage(1)));
        state.close_panel_detail();
        assert_eq!(hit(row, &state), Some(IslandHit::OpenNoticeDetail(0)));
    }

    #[test]
    fn music_hover_keeps_transport_until_leave_and_respects_toasts() {
        let mut state = IslandState::new(&Island::default());
        let now = Instant::now();
        let dwell = std::time::Duration::from_millis(100);
        let mut track = MediaSessionInfo { is_playing: true, ..Default::default() };
        state.update_media(Some(track.clone()));
        state.set_interaction(true, true);
        assert!(state.update_hover(true, now, dwell));
        assert!(state.hover_deadline().is_none());
        let button = quick_transport(376.0 - NOTCH_EAR - 14.0, 18.0)[1];
        let hit = |s: &IslandState| hit_test(376.0, 36.0, button.left + 14.0, 18.0, s);
        assert_eq!(hit(&state), Some(IslandHit::MediaPlayPause));
        state.show_toast(IslandToast { title: "提示".into(), detail: String::new(), expires_at: now + dwell });
        assert_eq!(hit(&state), Some(IslandHit::ToggleExpand));
        state.expire_toast(now + dwell);
        track.is_playing = false;
        state.update_media(Some(track));
        assert_eq!(hit(&state), Some(IslandHit::MediaPlayPause));
        state.update_hover(false, now + dwell, dwell);
        assert_eq!(state.mode(), IslandMode::Idle);
    }

    #[test]
    fn collapsing_panel_does_not_activate_invisible_compact_actions() {
        let mut state = IslandState::new(&Island::default());
        state.set_mode(IslandMode::Expanded);
        state.advance(std::time::Duration::from_secs(1));
        state.set_mode(IslandMode::Peek);
        let hit = |state: &IslandState| {
            let (w, h) = state.current_size_dips();
            hit_test(w, h, 40.0, 18.0, state)
        };
        assert_eq!(hit(&state), Some(IslandHit::ToggleExpand));
        state.advance(std::time::Duration::from_secs(1));
        assert_eq!(hit(&state), Some(IslandHit::PokeRobot));
    }

    #[test]
    fn idle_and_peek_expose_a_single_expand_action() {
        let mut state = IslandState::new(&Island::default());
        assert_eq!(state.current_size_dips(), (132.0, 36.0));
        assert_eq!(
            hit_test(132.0, 36.0, 66.0, 18.0, &state),
            Some(IslandHit::ToggleExpand)
        );
        assert_eq!(hit_test(132.0, 36.0, 132.0, 18.0, &state), None);
        state.set_mode(IslandMode::Peek);
        assert_eq!(
            hit_test(376.0, 36.0, 340.0, 18.0, &state),
            Some(IslandHit::ToggleExpand)
        );
        state.set_mode(IslandMode::Hidden);
        assert_eq!(hit_test(132.0, 36.0, 66.0, 18.0, &state), None);
    }

    #[test]
    fn seek_strip_maps_to_progress_fraction_with_endpoint_padding() {
        let mut state = IslandState::new(&Island::default());
        state.set_mode(IslandMode::Expanded);
        state.select_page(IslandPage::Media);
        state.advance(std::time::Duration::from_secs(1));
        state.update_media(Some(MediaSessionInfo {
            title: "Track".into(),
            artist: String::new(),
            album: String::new(),
            lyric: None,
            is_playing: false,
            can_seek: false,
            accent_rgb: None,
            artwork: None,
            source_app: "Player".into(),
            ..Default::default()
        }));
        let (width, height) = state.expanded_size_dips();
        let layout = Layout::new(width, height, &state);
        let strip = layout.seek_strip();
        let track = layout.progress;
        let middle = (track.left + track.right) / 2.0;
        let hit = |state: &IslandState, x, y| hit_test(width, height, x, y, state);
        assert_eq!(strip.bottom - strip.top, 14.0);
        assert_eq!(hit(&state, middle, strip.top), None);
        state.update_progress(Some(MediaProgress {
            position_seconds: 5.0,
            duration_seconds: 60.0,
            sampled_at: Instant::now(),
        }));
        for (x, fraction) in [(strip.left, 0.0), (middle, 0.5), (track.right, 1.0)] {
            assert_eq!(
                hit(&state, x, strip.top),
                Some(IslandHit::SeekBar { fraction })
            );
        }
        assert_eq!(hit(&state, middle, strip.top - 0.1), None);
        assert_eq!(hit(&state, middle, strip.bottom), None);
        state.set_panel_page(true);
        state.advance(std::time::Duration::from_secs(1));
        assert!(!matches!(
            hit(&state, middle, strip.top),
            Some(IslandHit::SeekBar { .. })
        ));
    }

    #[test]
    fn expanded_size_changes_keep_the_settings_hit_target_on_a_high_dpi_monitor() {
        let mut config = Island::default();
        let mut state = IslandState::new(&config);
        let monitor = RECT { left: 0, top: 0, right: 1050, bottom: 900 };
        state.set_mode(IslandMode::Expanded);

        config.expanded_size = lumi_core::config::IslandExpandedSize::ExtraLarge;
        state.set_expanded_dimensions(&config);
        state.fit_expanded_to_monitor(monitor, 144);
        state.advance(std::time::Duration::from_secs(2));
        let frame = IslandFrame::new(monitor, 144, &state);
        assert_eq!((frame.width, frame.height), (700.0, 400.0));
        let (layout, x, y) = Layout::expanded_frame(frame.width, frame.height, &state);
        assert_eq!(
            frame.hit_test(frame.x + x + layout.settings.left + 2.0, frame.y + y + layout.settings.top + 5.0, &state),
            Some(IslandHit::OpenSettings),
        );

        state.fit_expanded_to_monitor(monitor, 96);
        state.advance(std::time::Duration::from_secs(2));
        assert_eq!(state.current_size_dips(), (868.0, 400.0));
    }

    #[test]
    fn expansion_leaves_a_clear_gap_between_compact_and_expanded_content() {
        let phase = |t: f32| expansion_alphas(PEEK_SIZE.1 + t * (236.0 - PEEK_SIZE.1), 236.0);
        let (compact, expanded) = expansion_alphas(29.0, 236.0);
        assert!((compact - 1.0).abs() < 1e-5);
        assert_eq!(expanded, 0.0);
        let (compact, expanded) = phase(0.16);
        assert!((compact - 0.5).abs() < 1e-5);
        assert_eq!(expanded, 0.0);
        assert_eq!(phase(0.32), (0.0, 0.0));
        assert_eq!(phase(0.40), (0.0, 0.0));
        let (compact, expanded) = phase(0.46);
        assert_eq!(compact, 0.0);
        assert!(expanded < 1e-5);
        let (compact, expanded) = phase(0.73);
        assert_eq!(compact, 0.0);
        assert!((expanded - 0.5).abs() < 1e-5);
        let (compact, expanded) = phase(1.0);
        assert_eq!(compact, 0.0);
        assert!((expanded - 1.0).abs() < 1e-5);

        let mut state = IslandState::new(&Island::default());
        for source in [IslandMode::Idle, IslandMode::Peek] {
            state.set_mode(source);
            state.advance(std::time::Duration::from_secs(1));
            state.set_mode(IslandMode::Expanded);
            for _ in 0..30 {
                state.advance(std::time::Duration::from_millis(16));
                assert_eq!(state.compact_source, source);
            }
            state.set_mode(source);
            for _ in 0..30 {
                state.advance(std::time::Duration::from_millis(16));
                assert_eq!(state.compact_source, source);
            }
        }
    }

    #[test]
    fn panel_pages_expose_only_their_own_controls() {
        let mut state = IslandState::new(&Island { island_icon_nav: false, ..Island::default() });
        assert_eq!(hit_test(104.0, 26.0, 35.0, 76.0, &state), None);
        state.set_mode(IslandMode::Expanded);
        state.update_media(Some(MediaSessionInfo {
            title: "Track".into(),
            artist: "Artist".into(),
            album: String::new(),
            lyric: None,
            is_playing: true,
            can_seek: false,
            accent_rgb: None,
            artwork: None,
            source_app: "Player".into(),
            ..Default::default()
        }));
        state.update_endpoints(
            AudioFlow::Render,
            vec![device(AudioFlow::Render, "speakers")],
        );
        state.update_endpoints(AudioFlow::Capture, vec![device(AudioFlow::Capture, "mic")]);
        state.select_page(IslandPage::Media);
        state.advance(std::time::Duration::from_secs(1));
        let (width, height) = state.expanded_size_dips();
        let hit = |state: &IslandState, x, y| hit_test(width, height, x, y, state);
        let layout = Layout::new(width, height, &state);
        assert_eq!(
            hit(&state, layout.tabs[1].left + 8.0, 20.0),
            Some(IslandHit::PanelPage(1))
        );
        assert_eq!(
            hit(&state, layout.tabs[4].left + 8.0, 20.0),
            Some(IslandHit::PanelPage(4))
        );
        let dock_y = layout.transport[0].top + 12.0;
        assert_eq!(hit(&state, layout.transport[0].left + 12.0, dock_y), Some(IslandHit::MediaPrev));
        assert_eq!(hit(&state, layout.transport[1].left + 12.0, dock_y), Some(IslandHit::MediaPlayPause));
        assert_eq!(hit(&state, layout.transport[2].left + 12.0, dock_y), Some(IslandHit::MediaNext));
        assert_eq!(hit(&state, layout.lyrics.left + 12.0, dock_y), Some(IslandHit::TogglePanelLyrics));
        assert_eq!(hit(&state, layout.volume.left + 12.0, dock_y), None);
        state.render_devices[0].is_default = true;
        assert_eq!(hit(&state, layout.volume.left + 12.0, dock_y), Some(IslandHit::ToggleOutputMute));
        let bar = layout.volume_bar.expect("volume bar should be present");
        let bar_y = (bar.top + bar.bottom) * 0.5;
        assert_eq!(hit(&state, bar.left, bar_y), Some(IslandHit::SetOutputVolume { fraction: 0.0 }));
        assert_eq!(hit(&state, bar.right, bar_y), Some(IslandHit::SetOutputVolume { fraction: 1.0 }));
        state.select_page(IslandPage::Devices);
        state.advance(std::time::Duration::from_secs(1));
        let col_x = layout.columns[0].left + 16.0;
        let row_y = layout.columns[0].row(0).top + 12.0;
        assert_eq!(
            hit(&state, col_x, row_y),
            Some(IslandHit::SelectEndpoint {
                flow: AudioFlow::Render,
                device_id: "speakers".into()
            })
        );
        assert_eq!(
            hit(&state, layout.columns[1].left + 16.0, row_y),
            Some(IslandHit::SelectEndpoint {
                flow: AudioFlow::Capture,
                device_id: "mic".into()
            })
        );
        assert_eq!(hit(&state, 274.0, 145.0), None);
    }

    #[test]
    fn standard_modern_music_volume_slider_geometry_and_hit() {
        let config = Island { island_icon_nav: true, ..Island::default() };
        let mut state = IslandState::new(&config);
        state.set_mode(IslandMode::Expanded);
        state.update_endpoints(
            AudioFlow::Render,
            vec![AudioEndpoint {
                is_default: true,
                volume: 0.5,
                muted: false,
                ..device(AudioFlow::Render, "speakers")
            }],
        );
        state.select_page(IslandPage::Media);
        state.advance(std::time::Duration::from_secs(1));
        let (width, height) = state.expanded_size_dips();
        let layout = Layout::new(width, height, &state);
        assert_eq!(layout.tier, LayoutTier::Standard);
        let bar = layout.volume_bar.expect("Standard tier should show volume bar");
        assert!(layout.transport[2].right < layout.volume.left);
        assert!(layout.volume.right < bar.left);
        let hit = |x, y| hit_test(width, height, x, y, &state);
        let btn_y = (layout.volume.top + layout.volume.bottom) * 0.5;
        let bar_y = (bar.top + bar.bottom) * 0.5;
        assert_eq!(hit(layout.volume.left + 12.0, btn_y), Some(IslandHit::ToggleOutputMute));
        assert_eq!(hit(bar.left, bar_y), Some(IslandHit::SetOutputVolume { fraction: 0.0 }));
        assert_eq!(hit(bar.right, bar_y), Some(IslandHit::SetOutputVolume { fraction: 1.0 }));
        let mid = (bar.left + bar.right) * 0.5;
        match hit(mid, bar_y) {
            Some(IslandHit::SetOutputVolume { fraction }) => assert!((fraction - 0.5).abs() < 0.01),
            other => panic!("expected SetOutputVolume, got {other:?}"),
        }
    }

    #[test]
    fn music_volume_state_prefers_player_volume_and_hits_without_default_output() {
        let config = Island { island_icon_nav: true, ..Island::default() };
        let mut state = IslandState::new(&config);
        state.set_mode(IslandMode::Expanded);
        state.update_media(Some(MediaSessionInfo {
            title: "Track".into(),
            source_app: "Chrome".into(),
            volume: Some((65, false)),
            ..Default::default()
        }));
        state.select_page(IslandPage::Media);
        state.advance(std::time::Duration::from_secs(1));
        assert_eq!(music_volume_state(&state), Some((0.65, false)));
        let (width, height) = state.expanded_size_dips();
        let layout = Layout::new(width, height, &state);
        let bar = layout.volume_bar.expect("volume bar");
        let btn_y = (layout.volume.top + layout.volume.bottom) * 0.5;
        let bar_y = (bar.top + bar.bottom) * 0.5;
        assert_eq!(
            hit_test(width, height, layout.volume.left + 12.0, btn_y, &state),
            Some(IslandHit::ToggleOutputMute)
        );
        assert_eq!(
            hit_test(width, height, bar.left, bar_y, &state),
            Some(IslandHit::SetOutputVolume { fraction: 0.0 })
        );
        state.update_endpoints(
            AudioFlow::Render,
            vec![AudioEndpoint {
                is_default: true,
                volume: 0.2,
                muted: true,
                ..device(AudioFlow::Render, "speakers")
            }],
        );
        assert_eq!(music_volume_state(&state), Some((0.65, false)));
    }

    #[test]
    fn monitor_tabs_and_dots_fit_and_follow_visibility() {
        use lumi_core::config::{Devices, Quota, Weather};

        let mut config = Island { island_icon_nav: false, ..Island::default() };
        let mut state = IslandState::new(&config);
        state.set_mode(IslandMode::Expanded);
        state.select_page(IslandPage::Mail);
        state.advance(std::time::Duration::from_secs(1));
        assert_eq!(state.visible_pages(), [
            IslandPage::Companion, IslandPage::Media, IslandPage::Weather, IslandPage::Quota,
            IslandPage::Devices, IslandPage::Workspace, IslandPage::Mail, IslandPage::Extensions,
        ]);
        for (show_quota, show_device, count) in [
            (true, true, 8), (false, true, 7), (true, false, 8), (false, false, 7),
        ] {
            config.show_quota_tab = show_quota;
            config.show_device_tab = show_device;
            state.sync_monitor_settings(&config, &Quota::default(), &Devices::default(), &Weather::default());
            assert_eq!(state.current_page(), IslandPage::Mail);
            assert_eq!(state.page_offset(), (count - 2) as f32);
            let (width, height) = state.expanded_size_dips();
            let layout = Layout::new(width, height, &state);
            assert_eq!(layout.tabs.len(), count);
            assert_eq!(layout.dots.len(), count);
            assert!(layout.tabs[count - 1].right + 3.0 <= layout.settings.left - 8.0);
            assert_eq!((layout.dots[0].left + layout.dots[count - 1].right) / 2.0, width / 2.0);
            for (index, (&tab, &dot)) in layout.tabs.iter().zip(&layout.dots).enumerate() {
                for bounds in [tab, dot] {
                    assert_eq!(
                        hit_test(width, height, (bounds.left + bounds.right) / 2.0,
                            (bounds.top + bounds.bottom) / 2.0, &state),
                        Some(IslandHit::PanelPage(index)),
                    );
                }
            }
        }
    }

    #[test]
    fn workspace_hit_targets_follow_the_selected_tab_and_snapshot_revision() {
        use lumi_core::event::{ClipboardPreview, WorkspaceAction, WorkspaceOperation};

        let mut state = IslandState::new(&Island::default());
        state.set_mode(IslandMode::Expanded);
        state.select_page(IslandPage::Workspace);
        state.advance(std::time::Duration::from_secs(1));
        state.workspace.revision = 4;
        state.workspace.files.push("notes.md".into());
        state.workspace.clipboard_enabled = true;
        state.workspace.clipboard.push(ClipboardPreview {
            text: "hello".into(), pinned: false, copied_at: None,
        });
        let (width, height) = state.expanded_size_dips();
        let layout = Layout::new(width, height, &state);
        for (clipboard, operation) in [
            (false, WorkspaceOperation::RemoveFile(0)),
            (true, WorkspaceOperation::PinText(0)),
        ] {
            state.workspace_clipboard = clipboard;
            let expected = IslandHit::WorkspaceAction(WorkspaceAction { revision: 4, operation });
            let bounds = workspace_actions(&layout, &state).into_iter()
                .find(|action| action.hit == expected).unwrap().bounds;
            assert_eq!(hit_test(width, height, (bounds.left + bounds.right) / 2.0,
                (bounds.top + bounds.bottom) / 2.0, &state), Some(expected));
        }
    }

    #[test]
    fn gemini_quota_aliases_use_the_display_label() {
        assert_eq!(quota_provider_label("gemini"), "Gemini");
        assert_eq!(quota_provider_label(" GEMINI_LOCAL "), "Gemini");
    }

    #[test]
    fn balance_card_renders_the_brand_and_only_reported_details() {
        use lumi_core::event::QuotaBalanceDetails;
        use lumi_render::offscreen::OffscreenSurface;

        let state = IslandState::new(&Island::default());
        let mut item = QuotaSnapshot {
            provider: "deepseek".into(),
            source_account: "DeepSeek".into(),
            account_label: "DeepSeek".into(),
            used: 0.35,
            limit: 0.0,
            unit: "CNY".into(),
            reset_at: None,
            window_seconds: None,
            balance_details: None,
            status: QuotaStatus::Ok,
            accent_rgb: None,
        };
        let surface = OffscreenSurface::new(512, 172).unwrap();
        let area = rect(0.0, 0.0, 512.0, 172.0);
        let mut pixels = vec![0; 512 * 172 * 4];
        for light in [true, false] {
            item.balance_details = None;
            let palette = Palette::new(light);
            surface.draw_rgba(96, &mut pixels, |canvas| {
                draw_quota_metric(canvas, &state, area, &item, &palette)
            }).unwrap();
            assert!(pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[2] > 200 && pixel[0] < 140 && pixel[3] > 200));
            assert!(pixels[112 * 512 * 4..].as_chunks::<{ 512 * 4 }>().0.iter().all(|row| {
                row[166 * 4..].as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0)
            }));

            item.balance_details = Some(QuotaBalanceDetails { granted: None, topped_up: Some(0.35) });
            surface.draw_rgba(96, &mut pixels, |canvas| {
                draw_quota_metric(canvas, &state, area, &item, &palette)
            }).unwrap();
            assert!(pixels[112 * 512 * 4..132 * 512 * 4].as_chunks::<{ 512 * 4 }>().0.iter().any(|row| {
                row[166 * 4..].as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0)
            }));
        }
    }

    #[test]
    fn quota_tabs_show_four_providers_and_keep_overflow_reachable() {
        let mut state = IslandState::new(&Island::default());
        state.quota_enabled = true;
        let snapshot = |provider: &str, account: &str, status| QuotaSnapshot {
            provider: provider.into(),
            source_account: account.into(),
            account_label: account.into(),
            used: 25.0,
            limit: 100.0,
            unit: "%".into(),
            reset_at: None,
            window_seconds: None,
            balance_details: None,
            status,
            accent_rgb: None,
        };
        let mut codex_window = snapshot("codex_local", "Codex", QuotaStatus::Ok);
        codex_window.account_label = "Codex · 本周".into();
        state.update_quota(vec![
            snapshot("claude_local", "Claude", QuotaStatus::Error("暂无数据".into())),
            snapshot("codex_local", "Codex", QuotaStatus::Ok),
            codex_window,
            snapshot("gemini_local", "Gemini", QuotaStatus::Ok),
            snapshot("antigravity_local", "Antigravity", QuotaStatus::Ok),
            snapshot("deepseek", "API", QuotaStatus::Ok),
        ]);

        let (width, height) = state.expanded_size_dips();
        let layout = Layout::new(width, height, &state);
        let quota_tabs = |state: &IslandState| {
            quota_actions(&layout, state).into_iter()
                .filter_map(|action| match action.hit {
                    IslandHit::SelectQuota(index) => Some((index, action.active)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(quota_tabs(&state), [(0, false), (1, true), (3, false), (4, false)]);
        state.select_quota(4);
        state.step_quota(true);
        assert_eq!(quota_tabs(&state), [(5, true)]);

        state.update_quota(vec![snapshot("gemini_local", "Gemini", QuotaStatus::Ok)]);
        assert_eq!(quota_tabs(&state), [(0, true)]);
    }

    #[test]
    fn companion_summary_cards_open_only_visible_monitor_tabs() {
        use lumi_core::config::{Devices, Quota};

        let mut config = Island::default();
        let mut state = IslandState::new(&config);
        state.set_mode(IslandMode::Expanded);
        state.select_page(IslandPage::Companion);
        state.advance(std::time::Duration::from_secs(1));
        let (width, height) = state.expanded_size_dips();
        let layout = Layout::new(width, height, &state);
        let board = dashboard::Board::new(&layout, false);
        let hit = |bounds: D2D_RECT_F, state: &IslandState| {
            hit_test(width, height, bounds.left + 10.0, bounds.top + 10.0, state)
        };
        assert_eq!(hit(board.robot, &state), Some(IslandHit::PokeRobot));
        assert_eq!(hit(board.notices, &state), None);
        assert_eq!(hit(board.monitors, &state), Some(IslandHit::OpenDevicePage));

        config.show_quota_tab = false;
        config.show_device_tab = false;
        state.sync_monitor_settings(&config, &Quota::default(), &Devices::default(), &lumi_core::config::Weather::default());
        assert_eq!(hit(board.notices, &state), None);
        assert_eq!(hit(board.monitors, &state), None);
        assert!(board.salary.is_none());
        let manifest: lumi_sdk::Manifest = serde_json::from_str(include_str!(
            "../../../plugins/plugin-salary/manifest.json"
        )).unwrap();
        let now = std::time::Instant::now();
        assert!(state.replace_slots(vec![lumi_sdk::slots::PublishedSlot {
            key: lumi_sdk::slots::SlotKey {
                plugin_id: "salary".into(),
                generation: 1,
                address: lumi_sdk::slots::SlotAddress {
                    slot_id: "summary".into(),
                    item_id: "salary".into(),
                },
            },
            spec: manifest.slots[0].clone(),
            content: lumi_sdk::slots::SlotContent::Salary(lumi_sdk::slots::SalarySnapshot {
                amount: 24.0,
                rate: 0.02,
                progress: 0.2,
                status: "距下班 06:24".into(),
                per_minute: false,
                show_compact: true,
                config_revision: 1,
            }),
            expires: None,
            reaction: None,
        }], now));
        assert!(state.slots.grid().next().is_none());
        let configured = dashboard::Board::new(&layout, true);
        // 严格 2×2 四象限：无论是否挂载收入插件，搭子区域始终占左上 1/4。
        assert_eq!(board.robot, configured.robot);
        let salary = configured.salary.unwrap();
        assert_eq!(hit(salary, &state), Some(IslandHit::OpenSalarySettings));
        assert_eq!(hit(dashboard::coin_button_rect(salary), &state), Some(IslandHit::SalaryCoinRain));
        state.salary.as_mut().unwrap().progress = 1.0;
        state.trigger_coin_rain();
        assert_eq!(state.salary.as_ref().unwrap().amount, 24.0);
        assert!(state.salary_fx.particles.iter().any(|particle| {
            matches!(particle.kind, crate::salary_fx::ParticleKind::Coin3d { .. })
        }));
        assert!(state.replace_slots(Vec::new(), now));
        // 卸载收入插件后右下角自动回退为内置快捷速览卡
        assert_eq!(hit(salary, &state), Some(IslandHit::OpenPage(IslandPage::Media)));
        state.select_page(IslandPage::Extensions);
        state.advance(std::time::Duration::from_secs(1));
        let extensions = Layout::new(width, height, &state);
        assert_eq!(hit(extensions.content, &state), None);
        // 插件入口已移除旧版左侧边栏，内容区全宽渲染。
        assert_eq!(extensions.content.left, layout.content.left);
    }

    #[test]
    fn monitor_actions_are_hidden_without_data() {
        use lumi_core::config::{Devices, Quota, Weather};

        let config = Island::default();
        let mut state = IslandState::new(&config);
        state.set_mode(IslandMode::Expanded);
        state.select_page(IslandPage::Quota);
        state.advance(std::time::Duration::from_secs(1));
        let (width, height) = state.expanded_size_dips();
        let layout = Layout::new(width, height, &state);
        for enabled in [true, false] {
            state.sync_monitor_settings(
                &config,
                &Quota { enabled, ..Quota::default() },
                &Devices { enabled, ..Devices::default() },
                &Weather::default(),
            );
            assert!(quota_actions(&layout, &state).is_empty());
        }
        state.select_page(IslandPage::Devices);
        state.advance(std::time::Duration::from_secs(1));
        assert!(wireless_actions(&layout, &state).is_empty());
    }

    #[test]
    fn endpoint_pager_keeps_overflow_rows_accessible() {
        let mut state = IslandState::new(&Island::default());
        state.set_mode(IslandMode::Expanded);
        state.select_page(IslandPage::Media);
        state.advance(std::time::Duration::from_secs(1));
        state.update_endpoints(
            AudioFlow::Render,
            (0..6)
                .map(|index| device(AudioFlow::Render, &index.to_string()))
                .collect(),
        );

        let (width, height) = state.expanded_size_dips();
        let frame = IslandFrame::new(TEST_MONITOR, 96, &state);
        let hit = |x, y, state: &IslandState| frame.hit_test(frame.x + x, frame.y + y, state);
        let layout = Layout::new(width, height, &state);
        let pager = layout.columns[0].pager().expect("render endpoint pager");
        let pager_x = (pager.left + pager.right) / 2.0;
        let pager_y = (pager.top + pager.bottom) / 2.0;

        assert_eq!(hit(pager_x, pager_y, &state), None);
        state.select_page(IslandPage::Devices);
        state.advance(std::time::Duration::from_secs(1));
        assert_eq!(state.page_offset(), state.panel_page() as f32);
        let Some(IslandHit::NextEndpointPage(flow)) = hit(pager_x, pager_y, &state)
        else {
            panic!("the settled render endpoint pager should be clickable");
        };
        assert_eq!(flow, AudioFlow::Render);
        state.next_page(flow);

        let row = layout.columns[0].row(0);
        let row_x = (row.left + row.right) / 2.0;
        let row_y = (row.top + row.bottom) / 2.0;
        assert_eq!(
            hit(row_x, row_y, &state),
            Some(IslandHit::SelectEndpoint {
                flow: AudioFlow::Render,
                device_id: "4".into()
            })
        );
        assert_eq!(hit_test(width, 80.0, row_x, row_y, &state), None);
    }

    #[test]
    fn modern_icon_nav_removes_top_header_blank_area() {
        let state = IslandState::new(&Island {
            island_icon_nav: true,
            ..Island::default()
        });
        let (width, height) = state.expanded_size_dips();
        let layout = Layout::new(width, height, &state);
        assert!(layout.navigation.is_some());
        assert_eq!(layout.content.top, primitives::ISLAND_PAD + 1.0);
        assert!(layout.header.bottom <= layout.viewport.top);
        assert_eq!(layout.player.top, 73.0);
        assert_eq!(layout.progress.top, 121.0);
        assert_eq!(layout.columns[0].top, layout.content.top + AUDIO_OFFSET);
    }

    #[test]
    fn wheel_switch_respects_250ms_cooldown_and_scrollable_regions() {
        let mut state = IslandState::new(&Island::default());
        state.set_mode(IslandMode::Expanded);
        state.advance(std::time::Duration::from_secs(1));
        let t0 = Instant::now();
        let initial = state.panel_page();
        assert!(state.try_wheel_switch_panel(true, t0));
        let after_first = state.panel_page();
        assert_ne!(after_first, initial);
        // 250ms 内重复触发应被防抖忽略
        assert!(!state.try_wheel_switch_panel(true, t0 + std::time::Duration::from_millis(120)));
        assert_eq!(state.panel_page(), after_first);
        // 250ms 后允许再次切换
        assert!(state.try_wheel_switch_panel(true, t0 + std::time::Duration::from_millis(260)));
        assert_ne!(state.panel_page(), after_first);

        // 邮件列表区域应识别为可滚动内容区，避免滚轮误切板块
        state.select_page(IslandPage::Mail);
        state.advance(std::time::Duration::from_secs(1));
        let monitor = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let frame = IslandFrame::new(monitor, 96, &state);
        let (layout, ox, oy) = Layout::expanded_frame(frame.width, frame.height, &state);
        let cx = frame.x + ox + (layout.content.left + layout.content.right) * 0.5;
        let cy = frame.y + oy + (layout.content.top + layout.content.bottom) * 0.5;
        assert!(frame.is_scrollable_content(cx, cy, &state));
        let nav = layout.navigation.as_ref().unwrap();
        let dx = frame.x + ox + (nav.bar.left + nav.bar.right) * 0.5;
        let dy = frame.y + oy + (nav.bar.top + nav.bar.bottom) * 0.5;
        assert!(frame.is_on_dock(dx, dy, &state));
    }

    #[test]
    fn robot_padding_updates_standby_width_and_poke_hit_bounds() {
        let mut config = Island {
            style: "pill".into(),
            standby_icons: [Vec::new(), Vec::new()],
            ..Default::default()
        };
        let default_state = IslandState::new(&config);
        let (default_w, _) = default_state.current_size_dips();

        config.robot_padding_left = 24;
        config.robot_padding_right = 20;
        let mut padded_state = IslandState::new(&config);
        let (padded_w, _) = padded_state.current_size_dips();
        assert!((padded_w - (default_w + 16.0)).abs() < 0.01);

        padded_state.show_toast(IslandToast {
            title: "音量 50%".into(),
            detail: String::new(),
            expires_at: Instant::now() + std::time::Duration::from_secs(5),
        });
        assert_eq!(hit_test(360.0, 40.0, 54.0, 20.0, &padded_state), Some(IslandHit::PokeRobot));
        assert_eq!(hit_test(360.0, 40.0, 62.0, 20.0, &padded_state), Some(IslandHit::ToggleExpand));
    }

    #[test]
    fn percentage_quotas_use_concentric_rings_while_balance_stays_metric() {
        use lumi_core::config::IslandExpandedSize::*;
        use lumi_core::event::{QuotaSnapshot, QuotaStatus};
        use lumi_render::offscreen::OffscreenSurface;
        use std::time::Duration;

        let codex_5h = QuotaSnapshot {
            provider: "codex".into(),
            source_account: "Codex 订阅".into(),
            account_label: "Codex 订阅 · 5 小时".into(),
            used: 100.0,
            limit: 100.0,
            unit: "%".into(),
            reset_at: Some("2026-12-25T02:45:00+08:00".into()),
            window_seconds: Some(18_000),
            balance_details: None,
            status: QuotaStatus::Exhausted,
            accent_rgb: None,
        };
        let codex_wk = QuotaSnapshot {
            provider: "codex".into(),
            source_account: "Codex 订阅".into(),
            account_label: "Codex 订阅 · 本周".into(),
            used: 63.0,
            limit: 100.0,
            unit: "%".into(),
            reset_at: Some("2026-12-30T16:28:00+08:00".into()),
            window_seconds: Some(604_800),
            balance_details: None,
            status: QuotaStatus::Ok,
            accent_rgb: None,
        };
        let deepseek = QuotaSnapshot {
            provider: "deepseek".into(),
            source_account: "DeepSeek".into(),
            account_label: "DeepSeek".into(),
            used: 42.5,
            limit: 0.0,
            unit: "CNY".into(),
            reset_at: None,
            window_seconds: None,
            balance_details: None,
            status: QuotaStatus::Ok,
            accent_rgb: None,
        };

        for size in [Standard, Large, ExtraLarge] {
            let config = Island { expanded_size: size, ..Island::default() };
            let mut state = IslandState::new(&config);
            state.set_mode(IslandMode::Expanded);
            state.update_quota(vec![codex_5h.clone(), codex_wk.clone(), deepseek.clone()]);
            state.select_page(IslandPage::Quota);
            state.advance(Duration::from_secs(1));

            assert_eq!(quota_ring_rows(&state, &state.quota[0]).len(), 2);
            assert!(quota_ring_rows(&state, &state.quota[2]).is_empty());

            let (w, h) = state.expanded_size_dips();
            let layout = Layout::new(w, h, &state);
            let surface = OffscreenSurface::new(w as u32, h as u32).unwrap();
            let mut pixels = vec![0u8; (w as usize) * (h as usize) * 4];
            surface
                .draw_rgba(96, &mut pixels, |canvas| {
                    draw_expanded(canvas, h, &state, &config, &layout, &Palette::new(false))
                })
                .unwrap();
            assert!(pixels.iter().skip(3).step_by(4).any(|&a| a > 0));
        }
    }

    #[test]
    fn antigravity_multi_model_rings_and_extras_render_on_all_tiers() {
        use lumi_core::config::IslandExpandedSize::*;
        use lumi_core::event::{QuotaSnapshot, QuotaStatus};
        use lumi_render::offscreen::OffscreenSurface;
        use std::time::Duration;

        let make = |label: &str, used: f64, limit: f64, unit: &str, win: Option<i64>, reset: Option<&str>, status| QuotaSnapshot {
            provider: "antigravity_cli".into(),
            source_account: "Antigravity CLI".into(),
            account_label: format!("Antigravity CLI · {label}"),
            used,
            limit,
            unit: unit.into(),
            reset_at: reset.map(str::to_owned),
            window_seconds: win,
            balance_details: None,
            status,
            accent_rgb: None,
        };
        let items = vec![
            make("Claude/GPT 本周", 100.0, 100.0, "%", Some(604_800), Some("2026-12-27T04:11:00+08:00"), QuotaStatus::Exhausted),
            make("Gemini 5 小时", 66.37, 100.0, "%", Some(18_000), Some("2026-12-26T22:08:00+08:00"), QuotaStatus::Ok),
            make("Gemini 本周", 59.91, 100.0, "%", Some(604_800), Some("2026-12-27T16:22:00+08:00"), QuotaStatus::Ok),
            make("Claude/GPT 5 小时", 0.0, 0.0, "%", Some(18_000), None, QuotaStatus::Error("额度已停用".into())),
            make("积分", 0.0, 0.0, "积分", None, None, QuotaStatus::Ok),
        ];

        for size in [Standard, Large, ExtraLarge] {
            let config = Island { expanded_size: size, ..Island::default() };
            let mut state = IslandState::new(&config);
            state.quota_enabled = true;
            state.set_mode(IslandMode::Expanded);
            state.update_quota(items.clone());
            state.select_page(IslandPage::Quota);
            state.advance(Duration::from_secs(1));

            assert_eq!(quota_ring_rows(&state, &state.quota[0]).len(), 3);
            assert_eq!(crate::quota_windows::extras(&state.quota, &state.quota[0]).len(), 2);

            let (w, h) = state.expanded_size_dips();
            let layout = Layout::new(w, h, &state);
            let surface = OffscreenSurface::new(w as u32, h as u32).unwrap();
            let mut pixels = vec![0u8; (w as usize) * (h as usize) * 4];
            surface
                .draw_rgba(96, &mut pixels, |canvas| {
                    draw_expanded(canvas, h, &state, &config, &layout, &Palette::new(false))
                })
                .unwrap();
            assert!(pixels.iter().skip(3).step_by(4).any(|&a| a > 0));
        }
    }

    #[test]
    fn compact_salary_card_places_progress_bar_in_card_middle() {
        use lumi_core::config::IslandExpandedSize;
        use lumi_render::offscreen::OffscreenSurface;
        use lumi_sdk::slots::SalarySnapshot;
        use std::time::Duration;

        let config = Island {
            expanded_size: IslandExpandedSize::Standard,
            ..Island::default()
        };
        let mut state = IslandState::new(&config);
        state.set_mode(IslandMode::Expanded);
        state.select_page(IslandPage::Companion);
        state.salary = Some(SalarySnapshot {
            amount: 424.20,
            rate: 0.020,
            per_minute: false,
            progress: 0.90,
            status: "距下班 1h 12m".into(),
            show_compact: true,
            config_revision: 1,
        });
        state.advance(Duration::from_secs(1));
        let (w, h) = state.expanded_size_dips();
        let layout = Layout::new(w, h, &state);
        let board = dashboard::Board::new(&layout, true);
        let card = board.salary.unwrap();
        let surface = OffscreenSurface::new(w as u32, h as u32).unwrap();
        let mut pixels = vec![0u8; (w as usize) * (h as usize) * 4];
        surface
            .draw_rgba(96, &mut pixels, |canvas| {
                draw_expanded(canvas, h, &state, &config, &layout, &Palette::new(false))
            })
            .unwrap();
        let px = |x: f32, y: f32| -> [u8; 4] {
            let i = ((y.round() as usize) * (w as usize) + x.round() as usize) * 4;
            [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
        };
        let mid_bar = px(card.left + 40.0, card.top + 64.0);
        // 卡片中部进度条应呈现金色高亮（R > 180 且 G > 130）
        assert!(
            mid_bar[0] > 180 && mid_bar[1] > 130,
            "expected gold progress bar in middle of salary card, got {mid_bar:?}"
        );
        // 卡片最底缘不应再溢出金色进度条
        let bottom_edge = px(card.left + 40.0, card.bottom - 1.0);
        assert!(
            bottom_edge[0] < 100,
            "salary progress bar should not overflow onto bottom edge, got {bottom_edge:?}"
        );
    }
}
