//! 独立桌面编辑事务。只保留草稿，提交复用设置中心的后台表单队列。
//! 编辑画布与真实桌面 1:1 渲染对齐，支持实时时间/硬件/天气/外设/音乐数据同步与外扩阴影零裁切。
use super::*;
use crate::widget_edit::{self, History};
use crate::{DesktopEditor, DesktopTile, EditorTask};
use lumi_core::{
    config::{DesktopWidgets, normalize_surface_material_key},
    desktop_layout::{self as layout, Area, MATERIALS},
    display::monitors,
    event::{MediaProgress, MediaSessionInfo, WeatherSnapshot, WirelessDevice},
    theme,
};
use lumi_render::{offscreen::OffscreenSurface, widgets};
use slint::{Image, PhysicalPosition, PhysicalSize, Rgba8Pixel, SharedPixelBuffer};
use std::sync::{Arc, Mutex};
use windows::Win32::{
    Foundation::{FILETIME, RECT, SYSTEMTIME},
    System::{
        SystemInformation::{GetLocalTime, GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::GetSystemTimes,
    },
};

#[path = "widget_screens.rs"]
mod screens;
#[path = "widget_layouts.rs"]
mod widget_layouts;
use screens::{Canvas, Satellite};

/// 离屏渲染外扩阴影留白（DIP），与真实桌面画布双层物理阴影空间一致，确保阴影零裁切。
const SHADOW_PAD_X: f32 = 28.0;
const SHADOW_PAD_TOP: f32 = 18.0;
const SHADOW_PAD_BOTTOM: f32 = 36.0;
const HISTORY_CAP: usize = 60;
const DOCK_DRAG_ID: i32 = -10;
const DOCK_HEIGHT: f32 = 108.0;

#[derive(Default)]
struct LiveMediaState {
    media: Option<MediaSessionInfo>,
    progress: Option<MediaProgress>,
    revision: u64,
}

pub(super) struct Session {
    satellites: Vec<Satellite>,
    last_light: Option<bool>,
    wallpaper_generation: u64,
    trial: Option<DesktopWidgets>,
    editor: DesktopEditor,
    _shell: Option<std::sync::mpsc::Sender<()>>,
    #[cfg(not(test))]
    _smtc: Option<lumi_island::SmtcMonitor>,
    draft: DesktopWidgets,
    history: History,
    view: Option<String>,
    dock_monitor: Option<String>,
    dock_offset: [f32; 2],
    displays: Vec<lumi_core::display::Monitor>,
    original: DesktopWidgets,
    saved_locks: Vec<bool>,
    lock_overridden: Vec<bool>,
    persona_name: String,
    original_extras: widget_edit::WidgetExtras,
    draft_extras: widget_edit::WidgetExtras,
    preview_theme_delta: Option<super::materials::Delta>,
    surface: OffscreenSurface,
    surface_size: [u32; 2],
    screen: [f32; 2],
    work: RECT,
    full: RECT,
    dpi: u32,
    positions: [Area; layout::CAPACITY],
    blocks: Vec<Area>,
    timer: Timer,
    feedback: Timer,
    last_time_key: [u16; 6],
    cpu_pct: f32,
    mem_pct: f32,
    cpu_history: Vec<f32>,
    mem_history: Vec<f32>,
    prev_cpu_idle: u64,
    prev_cpu_total: u64,
    last_sys_poll: Option<Instant>,
    weather: Option<WeatherSnapshot>,
    devices: Vec<WirelessDevice>,
    media_shared: Arc<Mutex<LiveMediaState>>,
    last_media_rev: u64,
}

fn tile(a: Area) -> DesktopTile {
    DesktopTile {
        left: a.x,
        top: a.y,
        wide: a.w,
        tall: a.h,
        ..Default::default()
    }
}

fn read_cpu_times() -> Option<(u64, u64)> {
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()? };
    let to_u64 = |ft: FILETIME| ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64);
    Some((to_u64(idle), to_u64(kernel).saturating_add(to_u64(user))))
}

fn read_memory_load_pct() -> f32 {
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut status) }.is_ok() {
        status.dwMemoryLoad as f32
    } else {
        f32::NAN
    }
}

fn load_cached_weather() -> Option<WeatherSnapshot> {
    #[derive(serde::Deserialize)]
    struct DiskCache {
        snapshot: WeatherSnapshot,
    }
    let path = AppConfig::cache_dir().join("weather.json");
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() > 128 * 1024 {
        return None;
    }
    serde_json::from_slice::<DiskCache>(&bytes)
        .ok()
        .map(|c| c.snapshot)
}

fn time_key(now: SYSTEMTIME, seconds: bool) -> [u16; 6] {
    [
        now.wYear,
        now.wMonth,
        now.wDay,
        now.wHour,
        now.wMinute,
        if seconds { now.wSecond } else { 0 },
    ]
}

fn reserve_controls(blocks: &mut Vec<Area>, screen: [f32; 2]) {
    let [w, h] = screen;
    // 仅编辑时预留底部统一控制坞区域，不把该矩形写回布局配置。
    let dock_w = w.min(804.0);
    blocks.push(Area {
        x: ((w - dock_w) * 0.5).max(0.0),
        y: (h - 132.0).max(0.0),
        w: dock_w,
        h: 132.0,
    });
}

fn ensure_surface(
    surface: &mut OffscreenSurface,
    surface_size: &mut [u32; 2],
    req_w: u32,
    req_h: u32,
) -> bool {
    if req_w <= surface_size[0] && req_h <= surface_size[1] {
        return true;
    }
    let next_w = req_w.max(surface_size[0]).min(2048);
    let next_h = req_h.max(surface_size[1]).min(1536);
    match OffscreenSurface::new(next_w, next_h) {
        Ok(next) => {
            *surface = next;
            *surface_size = [next_w, next_h];
            true
        }
        Err(_) => false,
    }
}

impl Session {
    /// 桌面组件自身明暗状态（与真实桌面 `DesktopWidgetsModule` 100% 一致，独立于编辑 HUD 的深浅模式）。
    fn desktop_light(&self) -> bool {
        let hour = unsafe { GetLocalTime() }.wHour;
        widgets::base_light(
            &self.draft.theme_mode,
            theme::is_apps_light_theme(),
            self.draft_extras
                .auto_day_night_theme
                .then(|| (7..19).contains(&hour)),
            hour,
        )
    }

    /// 退出桌面编辑时恢复未手动改写锁态的组件到进入前的锁定状态。
    fn finalized_draft(&self) -> DesktopWidgets {
        let mut out = self.draft.clone();
        let count = out.slot_count().min(self.saved_locks.len());
        for i in 0..count {
            if !self.lock_overridden.get(i).copied().unwrap_or(false) {
                out.card_mut(i).locked = self.saved_locks[i];
            }
        }
        out
    }

    fn poll_system_metrics(&mut self, now: Instant, force: bool) -> bool {
        if !force
            && self
                .last_sys_poll
                .is_some_and(|t| now.duration_since(t) < Duration::from_millis(1500))
        {
            return false;
        }
        self.last_sys_poll = Some(now);
        let prev_cpu = self.cpu_pct;
        let prev_mem = self.mem_pct;
        if let Some((idle, total)) = read_cpu_times() {
            if self.prev_cpu_total > 0 && total > self.prev_cpu_total {
                let d_total = (total - self.prev_cpu_total) as f32;
                let d_idle = idle.saturating_sub(self.prev_cpu_idle) as f32;
                self.cpu_pct = ((1.0 - d_idle / d_total) * 100.0).clamp(0.0, 100.0);
            }
            self.prev_cpu_idle = idle;
            self.prev_cpu_total = total;
        }
        self.mem_pct = read_memory_load_pct();
        if self.cpu_pct.is_finite() {
            if self.cpu_history.len() >= HISTORY_CAP {
                self.cpu_history.remove(0);
            }
            self.cpu_history.push(self.cpu_pct);
        }
        if self.mem_pct.is_finite() {
            if self.mem_history.len() >= HISTORY_CAP {
                self.mem_history.remove(0);
            }
            self.mem_history.push(self.mem_pct);
        }

        (prev_cpu.is_nan() != self.cpu_pct.is_nan())
            || (prev_cpu.is_finite()
                && self.cpu_pct.is_finite()
                && (prev_cpu - self.cpu_pct).abs() >= 0.4)
            || (prev_mem.is_nan() != self.mem_pct.is_nan())
            || (prev_mem.is_finite()
                && self.mem_pct.is_finite()
                && (prev_mem - self.mem_pct).abs() >= 0.4)
    }

    fn notify(&self, text: &str) {
        self.editor.set_error_message(text.into());
        let weak = self.editor.as_weak();
        self.feedback.stop();
        self.feedback.start(
            TimerMode::SingleShot,
            Duration::from_millis(2600),
            move || {
                if let Some(ed) = weak.upgrade() {
                    ed.set_error_message(Default::default());
                }
            },
        );
    }

    fn monitor(&mut self) -> bool {
        let next = monitors();
        let topology_changed = !screens::same_topology(&next, &self.displays);
        if next.is_empty() {
            self.cancel_gesture();
            return false;
        }
        self.displays = next;
        let displays = &self.displays;
        if self
            .view
            .as_ref()
            .is_some_and(|name| !displays.iter().any(|m| m.matches_name(name)))
        {
            self.view = None;
        }
        if self
            .dock_monitor
            .as_ref()
            .is_some_and(|name| !displays.iter().any(|m| m.matches_name(name)))
        {
            self.dock_monitor = None;
            self.dock_offset = [0.0, 0.0];
        }
        let Some(m) = displays
            .iter()
            .find(|m| m.primary)
            .or_else(|| displays.first())
        else {
            return false;
        };
        if !topology_changed && self.work == m.work && self.full == m.area && self.dpi == m.dpi {
            return false;
        }
        self.cancel_gesture();
        // 屏幕变化后原先确认的范围可能已失效，不按新的屏幕集合静默重置。
        if self.editor.get_prompt() >= 2 {
            self.prompt(0);
        }
        self.work = m.work;
        self.full = m.area;
        self.dpi = m.dpi;
        let (w, h) = (
            (m.work.right - m.work.left) as u32,
            (m.work.bottom - m.work.top) as u32,
        );
        self.screen = [w as f32 * 96. / m.dpi as f32, h as f32 * 96. / m.dpi as f32];
        let win = self.editor.window();
        win.set_position(PhysicalPosition::new(m.work.left, m.work.top));
        win.set_size(PhysicalSize::new(w, h));

        true
    }

    fn sync_bounds(&mut self) -> bool {
        let moved = self.monitor();
        let moved = self.sync_satellites(moved) || moved;
        let blocks = layout::obstacles(self.work, self.dpi);
        if moved || self.blocks != blocks {
            self.blocks = blocks;
            self.editor.set_obstacles(ModelRc::from(
                self.blocks
                    .iter()
                    .copied()
                    .map(tile)
                    .collect::<Vec<_>>()
                    .as_slice(),
            ));
            true
        } else {
            false
        }
    }

    fn refresh(&mut self, redraw: Option<usize>) {
        self.refresh_where(|i, kind| match redraw {
            None => true,
            Some(j) => i == j || (kind == usize::MAX),
        });
    }

    fn refresh_where(&mut self, should_redraw: impl Fn(usize, usize) -> bool) {
        self.last_light = Some(self.desktop_light());
        self.layout_model();
        self.positions = self.render_canvas(
            Canvas {
                editor: self.editor.clone_strong(),
                work: self.work,
                full: self.full,
                dpi: self.dpi,
                screen: self.screen,
                blocks: self.blocks.clone(),
            },
            &should_redraw,
        );
        for index in 0..self.satellites.len() {
            let canvas = self.satellites[index].canvas();
            canvas.editor.set_clean(self.editor.get_clean());
            canvas.editor.set_prompt(self.editor.get_prompt());
            canvas.editor.set_reset_count(self.editor.get_reset_count());
            canvas.editor.set_selected(self.editor.get_selected());
            canvas.editor.set_trial(self.trial.is_some());
            canvas.editor.set_hud_dark(self.editor.get_hud_dark());
            let view = canvas.editor.clone_strong();
            self.render_canvas(canvas, &should_redraw);
            self.refresh_inspector(&view);
        }
        self.refresh_inspector(&self.editor);
        self.sync_dock();
    }

    fn dock_size(screen: [f32; 2]) -> [f32; 2] {
        [(screen[0] - 28.0).clamp(0.0, 788.0), DOCK_HEIGHT]
    }

    fn dock_monitor_index(&self) -> Option<usize> {
        if let Some(name) = self.dock_monitor.as_deref()
            && let Some(idx) = self.displays.iter().position(|m| m.matches_name(name))
        {
            return Some(idx);
        }
        self.displays.iter().position(|m| m.work == self.work)
    }

    fn sync_dock(&self) {
        let host_idx = self.dock_monitor_index();
        let host_is_primary = host_idx
            .map(|k| self.displays[k].work == self.work)
            .unwrap_or(true);
        self.editor.set_dock_hidden(!host_is_primary);
        self.editor.set_dock_on_satellite(false);
        self.editor.set_dock_ghost_active(false);
        if host_is_primary {
            self.editor.set_dock_offset_x(self.dock_offset[0]);
            self.editor.set_dock_offset_y(self.dock_offset[1]);
        }
        for v in &self.satellites {
            let canvas = v.canvas();
            let is_host = host_idx.is_some_and(|k| self.displays[k].work == canvas.work);
            canvas.editor.set_dock_hidden(false);
            canvas.editor.set_dock_on_satellite(is_host);
            canvas.editor.set_dock_ghost_active(false);
            if is_host {
                canvas.editor.set_dock_offset_x(self.dock_offset[0]);
                canvas.editor.set_dock_offset_y(self.dock_offset[1]);
            }
        }
    }

    fn clear_dock_ghost(&self) {
        self.editor.set_dock_ghost_active(false);
        for v in &self.satellites {
            v.editor.set_dock_ghost_active(false);
        }
    }

    fn project_point(
        src: &lumi_core::display::Monitor,
        dst: &lumi_core::display::Monitor,
        origin: [f32; 2],
        grab: [f32; 2],
    ) -> ([f32; 2], [f32; 2]) {
        let mut physical = [0.0f32; 2];
        let mut local = [0.0f32; 2];
        for (axis, (a, b)) in [(src.work.left, dst.work.left), (src.work.top, dst.work.top)]
            .into_iter()
            .enumerate()
        {
            physical[axis] = a as f32 + (origin[axis] + grab[axis]) * src.dpi.max(1) as f32 / 96.0;
            local[axis] = (physical[axis] - b as f32) * 96.0 / dst.dpi.max(1) as f32 - grab[axis];
        }
        (physical, local)
    }

    fn preview_dock_drag(&self, origin: [f32; 2], grab: [f32; 2]) {
        if origin[0] < -50_000.0 || self.satellites.is_empty() {
            self.clear_dock_ghost();
            return;
        }
        let Some(src_idx) = self.dock_monitor_index() else {
            self.clear_dock_ghost();
            return;
        };
        let src = &self.displays[src_idx];
        let src_screen = screens::size(src.work, src.dpi, self.screen);
        let [src_w, src_h] = Self::dock_size(src_screen);
        for dst in &self.displays {
            if dst.work == src.work {
                continue;
            }
            let Some(ed) = self.window_for(dst) else {
                continue;
            };
            let (_, local) = Self::project_point(src, dst, origin, grab);
            let dst_screen = screens::size(dst.work, dst.dpi, [1.0; 2]);
            let [dst_w, dst_h] = Self::dock_size(dst_screen);
            let overlaps = local[0] < dst_screen[0]
                && local[1] < dst_screen[1]
                && local[0] + src_w > 0.0
                && local[1] + src_h > 0.0;
            if overlaps {
                let x = local[0].clamp(4.0, (dst_screen[0] - dst_w - 4.0).max(4.0));
                let y = local[1].clamp(4.0, (dst_screen[1] - dst_h - 4.0).max(4.0));
                ed.set_dock_ghost_x(x);
                ed.set_dock_ghost_y(y);
                ed.set_dock_ghost_w(dst_w);
                ed.set_dock_ghost_h(dst_h);
                ed.set_dock_ghost_active(true);
            } else if ed.get_dock_ghost_active() {
                ed.set_dock_ghost_active(false);
            }
        }
    }

    fn place_dock(&mut self, origin: [f32; 2], grab: [f32; 2]) {
        self.clear_dock_ghost();
        if self.displays.is_empty() {
            return;
        }
        let Some(src_idx) = self.dock_monitor_index() else {
            return;
        };
        let src = self.displays[src_idx].clone();
        let ([px, py], _) = Self::project_point(&src, &src, origin, grab);
        let dst = self
            .displays
            .iter()
            .find(|m| {
                (m.area.left as f32..m.area.right as f32).contains(&px)
                    && (m.area.top as f32..m.area.bottom as f32).contains(&py)
            })
            .or_else(|| {
                self.displays.iter().min_by(|a, b| {
                    let dist = |m: &lumi_core::display::Monitor| {
                        let cx = px.clamp(m.area.left as f32, m.area.right as f32);
                        let cy = py.clamp(m.area.top as f32, m.area.bottom as f32);
                        (px - cx).powi(2) + (py - cy).powi(2)
                    };
                    dist(a).total_cmp(&dist(b))
                })
            })
            .cloned();
        let Some(dst) = dst else {
            self.sync_dock();
            return;
        };
        let (_, local) = Self::project_point(&src, &dst, origin, grab);
        let dst_screen = screens::size(dst.work, dst.dpi, self.screen);
        let [dst_w, dst_h] = Self::dock_size(dst_screen);
        let clamped_x = local[0].clamp(4.0, (dst_screen[0] - dst_w - 4.0).max(4.0));
        let clamped_y = local[1].clamp(4.0, (dst_screen[1] - dst_h - 4.0).max(4.0));
        let default_x = (dst_screen[0] - dst_w) / 2.0;
        let default_y = dst_screen[1] - dst_h - 16.0;
        self.dock_monitor = Some(dst.name.clone());
        self.dock_offset = [clamped_x - default_x, clamped_y - default_y];
        self.sync_dock();
    }

    fn render_canvas(
        &mut self,
        canvas: Canvas,
        should_redraw: &impl Fn(usize, usize) -> bool,
    ) -> [Area; layout::CAPACITY] {
        let cfg = &self.draft;
        let enabled = cfg.slots();
        let Canvas {
            editor,
            work,
            full,
            dpi,
            screen,
            blocks: obstacles,
        } = canvas;
        let mut blocks = obstacles.clone();
        if !editor.get_satellite() && !editor.get_clean() {
            reserve_controls(&mut blocks, screen);
        }
        let mut visible = enabled;
        if !self.displays.is_empty() {
            for (i, on) in visible.iter_mut().enumerate() {
                *on &= cfg
                    .card_monitor_index(i, &self.displays)
                    .is_some_and(|k| self.displays[k].work == work);
            }
        }
        let mut positions = layout::layout_slots(cfg, screen, &blocks, visible);
        // 编辑控制坞只为自动布局预留空间，手动定位在编辑与纯净预览中保持一致。
        if !editor.get_clean() && (0..cfg.slot_count()).any(|k| cfg.card(k).center.is_some()) {
            let manual: [bool; layout::CAPACITY] =
                std::array::from_fn(|i| visible[i] && cfg.card(i).center.is_some());
            let actual = layout::layout_slots(cfg, screen, &obstacles, manual);
            for (i, &placed) in manual.iter().enumerate() {
                if placed {
                    positions[i] = actual[i];
                }
            }
        }
        let dip_factor = 96.0 / dpi.max(1) as f32;
        let monitor_size = screens::size(full, dpi, screen);
        let _scope = lumi_render::wallpaper::monitor_scope(full, dpi);
        let work_offset = if full.right > full.left {
            [
                (work.left - full.left) as f32 * dip_factor,
                (work.top - full.top) as f32 * dip_factor,
            ]
        } else {
            [0.0, 0.0]
        };
        let render_dpi = dpi.clamp(96, 192);
        let dpi_scale = render_dpi as f32 / 96.0;
        let desktop_light = self.last_light.unwrap_or_else(|| self.desktop_light());
        let live_wallpaper = lumi_render::wallpaper::has_live_wallpaper();
        let (media_snapshot, progress_snapshot) = self
            .media_shared
            .lock()
            .ok()
            .map(|m| (m.media.clone(), m.progress))
            .unwrap_or((None, None));
        // 预览沿用隔离样例，避免把真实歌名与示例歌词拼在一起。
        let sample = enabled
            .iter()
            .enumerate()
            .any(|(i, &on)| on && cfg.kind(i) == layout::LYRICS_WIDGET_INDEX)
            .then(crate::lyrics_canvas::build_demo_lyrics);
        let sample_media = sample.as_ref().map(|l| lumi_core::event::MediaSessionInfo {
            title: l.title.clone(),
            artist: "歌词预览".into(),
            album: String::new(),
            lyric: None,
            is_playing: false,
            is_video: false,
            can_seek: false,
            accent_rgb: Some([125, 185, 245]),
            artwork: None,
            source_app: String::new(),
            song_id: None,
            volume: None,
        });
        let companion_preview = widgets::CompanionWidgetInfo {
            persona: self.persona_name.clone(),
            status: "随时在呢".into(),
            message: "随时都在，想聊什么都可以找我。".into(),
            hint: "在灵动岛或设置中心随时继续对话".into(),
        };
        let old = editor.get_tiles();
        let mut render_failed = false;
        let mut tiles = Vec::with_capacity(cfg.slot_count());

        for (i, a) in positions.iter().take(cfg.slot_count()).copied().enumerate() {
            let kind = cfg.kind(i);
            let [fw, fh] = cfg.base_size(i);
            let card_scale = (a.w / fw.max(1.0)).max(0.1);
            let mut item = tile(a);
            item.radius = lumi_render::widgets::layout::card_outer_radius(
                cfg.effective_size_class(i), fw, fh,
            ) * card_scale;
            item.title = cfg.slot_name(i).into();
            item.kind = kind as i32;
            item.active = enabled[i];
            item.locked = cfg.card(i).locked;
            item.effective_ambient = cfg.effective_ambient(i);
            item.scale = (cfg.scale(i) * 100.).round() as i32;
            item.pad_x = SHADOW_PAD_X * card_scale;
            item.pad_top = SHADOW_PAD_TOP * card_scale;
            item.pad_bottom = SHADOW_PAD_BOTTOM * card_scale;
            if visible[i] {
                let same_place = old.row_data(i).is_some_and(|prev| {
                    prev.active
                        && (prev.left - a.x).abs() < 0.5
                        && (prev.top - a.y).abs() < 0.5
                        && (prev.wide - a.w).abs() < 0.5
                        && (prev.tall - a.h).abs() < 0.5
                        && (prev.pad_x - item.pad_x).abs() < 0.5
                });
                if !should_redraw(i, kind)
                    && same_place
                    && let Some(prev) = old.row_data(i)
                {
                    item.image = prev.image;
                } else {
                    let canvas_w_dip = fw + SHADOW_PAD_X * 2.0;
                    let canvas_h_dip = fh + SHADOW_PAD_TOP + SHADOW_PAD_BOTTOM;
                    let px_w = (canvas_w_dip * dpi_scale).ceil().max(1.0) as u32;
                    let px_h = (canvas_h_dip * dpi_scale).ceil().max(1.0) as u32;
                    if ensure_surface(&mut self.surface, &mut self.surface_size, px_w, px_h) {
                        let [surf_w, surf_h] = self.surface_size;
                        let px_w = px_w.min(surf_w);
                        let px_h = px_h.min(surf_h);
                        let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(px_w, px_h);
                        let mut raw = vec![0u8; (surf_w * surf_h * 4) as usize];
                        let lyric_card = kind == layout::LYRICS_WIDGET_INDEX;
                        let data = widgets::Data {
                            media: if lyric_card {
                                sample_media.as_ref()
                            } else {
                                media_snapshot.as_ref()
                            },
                            media_progress: if lyric_card {
                                Some(lumi_core::event::MediaProgress {
                                    position_seconds: 5.8,
                                    duration_seconds: 18.0,
                                    sampled_at: Instant::now(),
                                })
                            } else {
                                progress_snapshot
                            },
                            cpu: self.cpu_pct,
                            mem: self.mem_pct,
                            cpu_history: &self.cpu_history,
                            mem_history: &self.mem_history,
                            weather: self.weather.as_ref(),
                            devices: &self.devices,
                            companion: Some(&companion_preview),
                            ..Default::default()
                        };
                        let frame_state = widgets::WidgetFrameState {
                            hover: 0.0,
                            wallpaper: (!live_wallpaper).then_some(
                                lumi_render::wallpaper::WallpaperViewport {
                                    monitor_size,
                                    card_origin: [work_offset[0] + a.x, work_offset[1] + a.y],
                                    card_scale,
                                },
                            ),
                            glass_intensity: self.draft_extras.glass_blur_strength,
                            live_wallpaper,
                            ..Default::default()
                        };
                        if self
                            .surface
                            .draw_rgba(render_dpi, &mut raw, |c| {
                                c.with_translation(SHADOW_PAD_X, SHADOW_PAD_TOP, || {
                                    widgets::draw_with_state(
                                        c,
                                        cfg,
                                        i,
                                        desktop_light,
                                        &data,
                                        frame_state,
                                    )?;
                                    if lyric_card && let Some(lines) = &sample {
                                        let size = cfg.effective_size_class(i);
                                        let rect = widgets::cards::lyrics::content_rect(
                                            size,
                                            cfg.effective_style_variant(i),
                                            cfg.lyrics_widget_show_controls,
                                        );
                                        let input = lumi_lyrics::LyricsFrameInput {
                                            width: rect.right - rect.left,
                                            height: rect.bottom - rect.top,
                                            style: &cfg.lyrics_widget_style,
                                            render_mode: "yrc",
                                            align: "center",
                                            font_size: match size {
                                                layout::WidgetSizeClass::Small => 14.0,
                                                layout::WidgetSizeClass::Banner => 15.0,
                                                _ => 21.0,
                                            },
                                            opacity: 1.0,
                                            show_translation: true,
                                            light_mode: widgets::widget_light(
                                                cfg,
                                                i,
                                                desktop_light,
                                                frame_state.wallpaper,
                                            ),
                                            accent_rgb: sample_media
                                                .as_ref()
                                                .and_then(|m| m.accent_rgb),
                                            lit_color_rgb: None,
                                            dim_color_rgb: None,
                                            artwork: None,
                                            lyrics: Some(lines),
                                            pos_secs: 5.8,
                                            duration_secs: Some(18.0),
                                            is_playing: false,
                                            dt_secs: 0.033,
                                            elapsed_secs: 5.8,
                                            hover_point: None,
                                        };
                                        c.with_clip(rect, || {
                                            c.with_translation(rect.left, rect.top, || {
                                                lumi_lyrics::LyricsEngine::new()
                                                    .draw(c, &input)
                                                    .map(|_| ())
                                            })
                                        })?;
                                    }
                                    Ok(())
                                })
                            })
                            .is_err()
                        {
                            render_failed = true;
                        }
                        let src_stride = surf_w as usize * 4;
                        let dst_stride = px_w as usize * 4;
                        for (src, dst) in raw
                            .chunks_exact(src_stride)
                            .take(px_h as usize)
                            .zip(buf.make_mut_bytes().chunks_exact_mut(dst_stride))
                        {
                            dst.copy_from_slice(&src[..dst_stride]);
                        }
                        item.image = Image::from_rgba8_premultiplied(buf);
                    } else {
                        render_failed = true;
                    }
                }
            }
            tiles.push(item);
        }
        if render_failed {
            self.notify("预览渲染失败，请取消后重试。");
        }

        let ui = &editor;
        ui.set_can_undo(self.history.can_undo());
        ui.set_can_redo(self.history.can_redo());
        ui.set_screens(widget_edit::screen_labels(&self.displays));
        ui.set_view_screen(
            self.displays
                .iter()
                .position(|m| {
                    self.view
                        .as_ref()
                        .map_or(m.work == self.work, |name| m.matches_name(name))
                })
                .map_or(0, |k| k as i32 + 1),
        );
        // 保持模型对象，避免拖动松手时销毁仍持有指针捕获的 TouchArea。
        if let Some(model) = old.as_any().downcast_ref::<VecModel<DesktopTile>>()
            && model.row_count() == tiles.len()
        {
            for (i, t) in tiles.into_iter().enumerate() {
                model.set_row_data(i, t);
            }
        } else {
            ui.set_tiles(ModelRc::new(VecModel::from(tiles)));
        }
        positions
    }

    fn refresh_inspector(&self, ui: &DesktopEditor) {
        let cfg = &self.draft;
        let selected_raw = ui.get_selected();
        let selected = selected_raw as usize;
        let target = if selected_raw >= 0 && selected < cfg.slot_count() {
            cfg.card_monitor_index(selected, &self.displays)
                .and_then(|k| self.window_for(&self.displays[k]))
                .unwrap_or(&self.editor)
        } else if selected_raw < -1 {
            self.view
                .as_deref()
                .and_then(|name| self.displays.iter().find(|m| m.matches_name(name)))
                .and_then(|m| self.window_for(m))
                .unwrap_or(&self.editor)
        } else {
            &self.editor
        };
        let local = std::ptr::eq(target.window(), ui.window());
        ui.set_local_inspector(local);
        if ui.get_satellite() && !local {
            return;
        }
        ui.set_global_material(widget_edit::canonical_material_index(&cfg.material));
        ui.set_global_theme_mode(widget_edit::global_theme_index(
            cfg,
            self.draft_extras.auto_day_night_theme,
        ));
        ui.set_global_glass(self.draft_extras.glass_blur_strength as i32);
        ui.set_day_night(self.draft_extras.auto_day_night_theme);
        ui.set_weather_auto_ip(
            self.draft_extras
                .weather_location_mode
                .eq_ignore_ascii_case("auto_ip"),
        );
        ui.set_weather_city(self.draft_extras.weather_city.as_str().into());
        ui.set_weather_fahrenheit(
            self.draft_extras
                .weather_temp_unit
                .eq_ignore_ascii_case("fahrenheit"),
        );
        ui.set_weather_wind_ms(
            !self
                .draft_extras
                .weather_wind_unit
                .eq_ignore_ascii_case("kmh"),
        );
        ui.set_weather_interval_idx(widget_edit::weather_interval_index(
            self.draft_extras.weather_refresh_interval_mins,
        ));
        ui.set_weather_aqi(self.draft_extras.weather_enable_aqi);
        ui.set_dev_low_threshold(self.draft_extras.devices_low_battery_threshold as i32);
        ui.set_dev_poll_idx(widget_edit::devices_poll_index(
            self.draft_extras.devices_poll_interval_secs,
        ));
        ui.set_dev_show_offline(self.draft_extras.devices_show_offline);
        ui.set_dev_earbuds_detail(self.draft_extras.devices_show_earbuds_detail);
        ui.set_pause(cfg.fullscreen_pause);
        ui.set_ambient(cfg.ambient);
        ui.set_avoid(cfg.avoid);
        ui.set_secondary(cfg.monitor == "secondary");
        let index = ui.get_selected() as usize;
        if index < cfg.slot_count() {
            let selected = cfg.card(index);
            let kind = cfg.kind(index);
            ui.set_target_screen(widget_edit::screen_choice(
                &self.displays,
                selected.monitor.as_deref(),
            ));
            ui.set_material(widget_edit::canonical_material_index(&selected.material));
            ui.set_card_theme_mode(widget_edit::theme_mode_index(
                selected.theme_mode.as_deref(),
            ));
            ui.set_card_ambient_mode(widget_edit::ambient_mode_index(selected.ambient));
            ui.set_material_label(
                widget_edit::material_display_label(&selected.material, &cfg.material).into(),
            );
            ui.set_show_glass(widget_edit::effective_shows_glass(
                &selected.material,
                &cfg.material,
            ));
            let card_glass_custom = selected.glass_intensity.is_some();
            let card_glass = selected
                .glass_intensity
                .unwrap_or(self.draft_extras.glass_blur_strength)
                .min(100);
            ui.set_card_glass(card_glass as i32);
            ui.set_card_glass_custom(card_glass_custom);
            ui.set_card_glass_text(
                if card_glass_custom {
                    format!("{card_glass}%")
                } else {
                    format!("跟随 {card_glass}%")
                }
                .into(),
            );
            ui.set_show_opacity(widget_edit::effective_shows_opacity(
                &selected.material,
                &cfg.material,
            ));
            ui.set_opacity_value(selected.opacity as i32);
            ui.set_hide_done(selected.hide_done);
            ui.set_size_options(widget_edit::size_class_labels(kind));
            ui.set_size_index(widget_edit::active_size_class_index(cfg, index));
            ui.set_size_dim_text(widget_edit::size_class_dim_text(cfg, index).into());
            ui.set_variant_options(widget_edit::style_variant_labels(kind));
            ui.set_variant_index(widget_edit::active_style_variant_index(cfg, index));
            ui.set_lyric_effects(widget_edit::lyric_effect_labels());
            ui.set_lyric_effect(widget_edit::lyric_effect_index(cfg));
            ui.set_lyric_controls(cfg.lyrics_widget_show_controls);
            ui.set_widget_hint(widget_edit::widget_hint_text(kind).into());
            let projected = cfg.projected(index);
            if kind == 3 {
                if ui.get_event_name().as_str() != projected.countdown_title {
                    ui.set_event_name(projected.countdown_title.as_str().into())
                }
                if ui.get_event_date().as_str() != projected.countdown_target_date {
                    ui.set_event_date(projected.countdown_target_date.as_str().into())
                }
            }
            ui.set_seconds(projected.clock_show_seconds);
            ui.set_date_on(projected.clock_show_date);
            if kind == 7 {
                ui.set_tasks(ModelRc::new(VecModel::from(
                    projected
                        .todos
                        .iter()
                        .map(|t| EditorTask {
                            label: t.text.as_str().into(),
                            done: t.done,
                        })
                        .collect::<Vec<_>>(),
                )));
            }
        }
    }

    fn reset_targets(&self, scope: i32) -> Vec<usize> {
        let cfg = &self.draft;
        let selected = self.editor.get_selected() as usize;
        let slots = cfg.slots();
        (0..cfg.slot_count())
            .filter(|&i| {
                slots[i]
                    && !cfg.card(i).locked
                    && match scope {
                        3 => i == selected,
                        4 => self.displays.iter().enumerate().any(|(k, m)| {
                            self.view
                                .as_ref()
                                .map_or(m.work == self.work, |id| m.matches_name(id))
                                && cfg.card_monitor_index(i, &self.displays) == Some(k)
                                && cfg
                                    .card(i)
                                    .monitor
                                    .as_ref()
                                    .is_none_or(|name| m.matches_name(name))
                        }),
                        5 => true,
                        _ => false,
                    }
            })
            .collect()
    }

    fn prompt(&self, mode: i32) {
        let count = self.reset_targets(mode).len() as i32;
        for ui in std::iter::once(&self.editor).chain(self.satellites.iter().map(|v| &v.editor)) {
            ui.set_reset_count(count);
            ui.set_prompt(mode);
        }
    }

    fn nudge(&mut self, i: usize, horizontal: bool, delta: i32) {
        if i >= self.draft.slot_count() {
            return;
        }
        if self.draft.card(i).locked {
            self.notify("请先解锁组件。");
            return;
        }
        let Some(k) = self.draft.card_monitor_index(i, &self.displays) else {
            return;
        };
        let m = &self.displays[k];
        let Some(t) = self.window_for(m).and_then(|e| e.get_tiles().row_data(i)) else {
            return;
        };
        if t.wide <= 0. {
            return;
        }
        let screen = screens::size(m.work, m.dpi, [1.; 2]);
        let mut area = Area {
            x: t.left,
            y: t.top,
            w: t.wide,
            h: t.tall,
        };
        if horizontal {
            area.x += delta as f32
        } else {
            area.y += delta as f32
        }
        let old = self.draft.clone();
        self.draft.card_mut(i).center =
            Some(layout::snap_area(area, screen, &[], 0.).center(screen));
        self.history.record_state(
            (
                old,
                self.lock_overridden.clone(),
                Some(self.draft_extras.clone()),
            ),
            (&self.draft, &self.lock_overridden, Some(&self.draft_extras)),
            "nudge",
            i,
        );
        self.refresh(Some(i));
    }

    fn action(&mut self, action: &str, n: i32) {
        if self.editor.get_busy() {
            return;
        }
        let i = self.editor.get_selected() as usize;
        let j = n as usize;
        if action == "prompt" {
            self.prompt(n);
            return;
        }
        if self.editor.get_prompt() != 0 && action != "reset" {
            return;
        }
        if self.trial.is_some() && !matches!(action, "apply-plan" | "discard-plan") {
            return;
        }
        if matches!(action, "move-x" | "move-y") {
            self.nudge(i, action == "move-x", n);
            return;
        }
        let reset = if action == "reset" && self.editor.get_prompt() == n && (3..=5).contains(&n) {
            let items = self.reset_targets(n);
            self.prompt(0);
            items
        } else {
            Vec::new()
        };
        if matches!(
            action,
            "try-plan"
                | "apply-plan"
                | "discard-plan"
                | "duplicate"
                | "save-plan"
                | "rename-plan"
                | "delete-plan"
                | "adaptive"
        ) {
            if let Err(message) = self.layout_action(action, j) {
                self.notify(message);
            } else {
                self.refresh(None);
            }
            return;
        }
        let old = self.draft.clone();
        let old_locks = self.lock_overridden.clone();
        let old_extras = self.draft_extras.clone();
        let mut content = (i >= layout::COUNT
            && i < self.draft.slot_count()
            && matches!(
                action,
                "clock" | "date" | "seconds" | "event" | "add" | "delete" | "done"
            ))
        .then(|| self.draft.projected(i).into_owned());
        let cfg = content.as_mut().unwrap_or(&mut self.draft);
        let mut redraw = Some(i);
        match action {
            "undo" | "redo" => {
                self.history.step_state(
                    cfg,
                    &mut self.lock_overridden,
                    Some(&mut self.draft_extras),
                    action == "redo",
                );
                self.editor
                    .set_event_name(cfg.countdown_title.as_str().into());
                self.editor
                    .set_event_date(cfg.countdown_target_date.as_str().into());
                if i >= cfg.slot_count() && self.editor.get_selected() >= 0 {
                    self.editor.set_selected(-1);
                }

                self.refresh(None);
                return;
            }
            "dock-reset" => {
                self.dock_offset = [0.0, 0.0];
                self.sync_dock();
                return;
            }
            "view" if j <= self.displays.len() => {
                let target_name = j.checked_sub(1).map(|k| self.displays[k].name.clone());
                self.view = target_name.clone();
                self.dock_monitor = target_name;
                self.dock_offset = [0.0, 0.0];
                self.sync_dock();
                if let Some(k) = j.checked_sub(1)
                    && let Some(target_win) = self.window_for(&self.displays[k])
                {
                    let _ = target_win.show();
                    target_win.window().request_redraw();
                }
                if j > 0 {
                    self.notify(&format!("已切换至屏 {j}"));
                }
                redraw = None;
            }
            "screen" if i < cfg.slot_count() && !cfg.card(i).locked && j <= self.displays.len() => {
                cfg.card_mut(i).monitor = j.checked_sub(1).map(|k| self.displays[k].name.clone());

                redraw = None;
            }
            "set-clean" => {
                self.editor.set_clean(n != 0);
                return;
            }
            "preview" => {}
            "select" if (-3..cfg.slot_count() as i32).contains(&n) => {
                if self.editor.get_selected() != n {
                    self.history.end_group();
                }
                self.editor.set_selected(n);
            }
            "monitor" => {
                self.view = None;
                cfg.monitor = if n == 1 { "secondary" } else { "primary" }.into();
                self.sync_bounds();
            }
            "pause" => cfg.fullscreen_pause = n != 0,
            "avoid" => cfg.avoid = n != 0,
            "ambient" => {
                cfg.ambient = n != 0;
                redraw = None;
            }
            "follow-all" => {
                for k in 0..cfg.slot_count() {
                    cfg.card_mut(k).material = "follow".into();
                }
                redraw = None;
            }
            "cycle" if j < cfg.slot_count() && !cfg.card(j).locked => {
                let raw = if cfg.card(j).material == "follow" {
                    &cfg.material
                } else {
                    &cfg.card(j).material
                };
                let next = match normalize_surface_material_key(raw) {
                    "liquid_glass" => "acrylic",
                    "acrylic" => "mica",
                    "mica" => "solid",
                    "solid" => "metal",
                    "borderless" => "glass",
                    "metal" => "paper",
                    "paper" => "obsidian",
                    "obsidian" => "borderless",
                    _ => "liquid_glass",
                };
                cfg.card_mut(j).material = next.into();
                redraw = Some(j);
            }
            "global" if (1..MATERIALS.len()).contains(&j) => {
                // 只有显式“全部跟随”才清除单独设置的材质。
                cfg.material = MATERIALS[j].into();
                redraw = None;
            }
            "material" if i < cfg.slot_count() && j < MATERIALS.len() => {
                cfg.card_mut(i).material = MATERIALS[j].into();
                redraw = Some(i);
            }
            "card-theme" if i < cfg.slot_count() => {
                cfg.card_mut(i).theme_mode = widget_edit::theme_mode_key(n).map(str::to_owned);
                redraw = Some(i);
            }
            "card-ambient" if i < cfg.slot_count() => {
                cfg.card_mut(i).ambient = widget_edit::ambient_mode_value(n);
                redraw = Some(i);
            }
            "global-theme" => {
                cfg.theme_mode = widget_edit::global_theme_key(n).into();
                redraw = None;
            }
            "card-glass" if i < cfg.slot_count() => {
                cfg.card_mut(i).glass_intensity = Some(n.clamp(0, 100) as u32);
                redraw = Some(i);
            }
            "glass-reset" if i < cfg.slot_count() => {
                cfg.card_mut(i).glass_intensity = None;
                redraw = Some(i);
            }
            "global-glass" => {
                self.draft_extras.glass_blur_strength = n.clamp(0, 100) as u32;
                redraw = None;
            }
            "day-night" => {
                self.draft_extras.auto_day_night_theme = n != 0;
                redraw = None;
            }
            "weather-loc" => {
                self.draft_extras.weather_location_mode =
                    if n == 0 { "auto_ip" } else { "manual" }.into();
                redraw = Some(usize::MAX);
            }
            "weather-temp" => {
                self.draft_extras.weather_temp_unit =
                    if n == 1 { "fahrenheit" } else { "celsius" }.into();
                redraw = Some(usize::MAX);
            }
            "weather-wind" => {
                self.draft_extras.weather_wind_unit = if n == 1 { "ms" } else { "kmh" }.into();
                redraw = Some(usize::MAX);
            }
            "weather-interval" => {
                self.draft_extras.weather_refresh_interval_mins =
                    widget_edit::weather_interval_value(j);
                redraw = Some(usize::MAX);
            }
            "weather-aqi" => {
                self.draft_extras.weather_enable_aqi = n != 0;
                redraw = Some(usize::MAX);
            }
            "dev-low" => {
                self.draft_extras.devices_low_battery_threshold = n.clamp(10, 50) as u32;
                redraw = Some(usize::MAX);
            }
            "dev-poll" => {
                self.draft_extras.devices_poll_interval_secs = widget_edit::devices_poll_value(j);
                redraw = Some(usize::MAX);
            }
            "dev-offline" => {
                self.draft_extras.devices_show_offline = n != 0;
                redraw = Some(usize::MAX);
            }
            "dev-earbuds" => {
                self.draft_extras.devices_show_earbuds_detail = n != 0;
                redraw = Some(usize::MAX);
            }
            "size-class" if i < cfg.slot_count() => {
                if !widget_edit::apply_size_class(cfg, i, j) {
                    return;
                }
                redraw = Some(i);
            }
            "lyric-effect" | "lyric-controls" => {
                if !widget_edit::apply_lyric_option(cfg, i, action, j) {
                    return;
                }
                redraw = None;
            }
            "variant" if i < cfg.slot_count() => {
                if !widget_edit::apply_style_variant(cfg, i, j) {
                    return;
                }
                redraw = Some(i);
            }
            "opacity" if i < cfg.slot_count() => cfg.card_mut(i).opacity = n.clamp(10, 100) as u32,
            "toggle" if j < cfg.slot_count() => {
                let next_on = !cfg.slots()[j];
                cfg.set_slot(j, next_on);
                if !next_on {
                    self.cancel_gesture();
                    self.history.end_group();
                    if i == j {
                        self.editor.set_selected(-1);
                    }
                }
                redraw = Some(j);
            }
            "lock" if j < cfg.slot_count() => {
                cfg.card_mut(j).locked = !cfg.card(j).locked;
                if j >= self.lock_overridden.len() {
                    self.lock_overridden.resize(j + 1, false);
                }
                self.lock_overridden[j] = true;
            }
            "reset" => {
                for k in reset {
                    let binding = cfg.card(k).monitor.clone();
                    reset_position(cfg, k);
                    cfg.card_mut(k).monitor = binding;
                }
                redraw = None;
            }
            "open-chat" => {
                std::thread::spawn(|| {
                    let _ = native::open_chat();
                });
                return;
            }
            "clock" if j < 5 => {
                cfg.clock_style =
                    ["minimal_typo", "flip_card", "glass_pill", "modern", "serif"][j].into();
                if i < cfg.slot_count() && cfg.kind(i) == 0 {
                    cfg.card_mut(i).style_variant = None;
                }
                redraw = Some(i);
            }
            "seconds" => cfg.clock_show_seconds = n != 0,
            "date" => cfg.clock_show_date = n != 0,
            "hide" if i < cfg.slot_count() => cfg.card_mut(i).hide_done = n != 0,
            "event" => {
                cfg.countdown_title = self.editor.get_event_name().to_string();
                cfg.countdown_target_date = self.editor.get_event_date().trim().to_string();
                if i < layout::COUNT && !cfg.countdown_items.is_empty() {
                    let active = cfg
                        .countdown_active_index
                        .min(cfg.countdown_items.len() - 1);
                    cfg.countdown_items[active].title = cfg.countdown_title.clone();
                    cfg.countdown_items[active].target_date = cfg.countdown_target_date.clone();
                }
                if n == 1
                    && !cfg.countdown_target_date.is_empty()
                    && widgets::days_until(&cfg.countdown_target_date).is_none()
                {
                    self.notify("请输入有效日期，例如 2027-01-01。");
                }
            }
            "add" => {
                let text = self.editor.get_task_text().trim().to_string();
                if text.is_empty() || text.chars().count() > 100 || cfg.todos.len() >= 100 {
                    self.notify("待办限 1–100 字，最多 100 项。");
                    return;
                }
                cfg.todos.push(layout::Todo { text, done: false });
                self.editor.set_task_text(Default::default());
            }
            "done" if j < cfg.todos.len() => cfg.todos[j].done = !cfg.todos[j].done,
            "delete" if j < cfg.todos.len() => {
                cfg.todos.remove(j);
            }
            "anchor" if i < cfg.slot_count() && !cfg.card(i).locked => {
                if n < 0 {
                    reset_position(cfg, i);
                    self.view = None;
                    self.sync_bounds();
                } else if n < 9 {
                    cfg.card_mut(i).center = Some([n % 3 * 5000, n / 3 * 5000]);
                }
            }
            _ => return,
        }
        if matches!(action, "add" | "done" | "delete") || (action == "toggle" && j == 7) {
            redraw = None;
        }

        if let Some(src) = content {
            self.draft.set_content(i, &src);
        }
        self.history.record_state(
            (old, old_locks, Some(old_extras)),
            (&self.draft, &self.lock_overridden, Some(&self.draft_extras)),
            action,
            i,
        );
        self.refresh(redraw);
    }
}

fn reset_position(cfg: &mut DesktopWidgets, i: usize) {
    let d = DesktopWidgets::default();
    cfg.card_mut(i).center = None;
    cfg.card_mut(i).monitor = None;
    match i {
        0 => (cfg.clock_x_pct, cfg.clock_y_pct) = (d.clock_x_pct, d.clock_y_pct),
        1 => {
            (cfg.lyric_card_x_pct, cfg.lyric_card_y_pct) = (d.lyric_card_x_pct, d.lyric_card_y_pct)
        }
        2 => {
            (cfg.system_ring_x_pct, cfg.system_ring_y_pct) =
                (d.system_ring_x_pct, d.system_ring_y_pct)
        }
        3 => (cfg.countdown_x_pct, cfg.countdown_y_pct) = (d.countdown_x_pct, d.countdown_y_pct),
        _ => {}
    }
}

impl Session {
    pub(super) fn has_preview_theme_delta(&self) -> bool {
        self.preview_theme_delta.is_some()
    }
}

impl Controller {
    pub(super) fn bind_desktop(self: &Rc<Self>, ui: &SettingsCenter) {
        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        ui.global::<Settings>().on_edit_desktop(move || {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                ctl.start_desktop_edit(&ui, false);
            }
        });
        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        ui.global::<Settings>().on_edit_desktop_mode(move |use_preview| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                ctl.start_desktop_edit(&ui, use_preview);
            }
        });
    }

    fn start_desktop_edit(self: &Rc<Self>, ui: &SettingsCenter, use_preview: bool) {
        if self.desktop.borrow().is_some() || ui.global::<Settings>().get_form_busy() {
            return;
        }
        if self.desktop_start.running() {
            return;
        }
        self.ipc.preview(PREVIEW_END);
        let (ready, rx) = std::sync::mpsc::channel();
        let (release, wait) = std::sync::mpsc::channel();
        // Explorer 负责收起、还原常规窗口。COM 调用在后台线程完成，编辑器销毁时自动释放。
        std::thread::spawn(move || {
            use windows::Win32::{
                System::Com::*,
                UI::Shell::{IShellDispatch, Shell},
            };
            // SAFETY: 在同一个线程上初始化、使用和释放 COM 对象。
            unsafe {
                if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                    return;
                }
                if let Ok(shell) = CoCreateInstance::<_, IShellDispatch>(
                    &Shell,
                    None,
                    CLSCTX_INPROC_SERVER | CLSCTX_LOCAL_SERVER,
                ) && shell.MinimizeAll().is_ok()
                {
                    let _ = ready.send(());
                    let _ = wait.recv();
                    let _ = shell.UndoMinimizeALL();
                }
                CoUninitialize();
            }
        });
        let mut release = Some(release);
        let owner = Rc::downgrade(self);
        let main = ui.as_weak();
        let start = Instant::now();
        self.desktop_start
            .start(TimerMode::Repeated, Duration::from_millis(60), move || {
                let (Some(ctl), Some(ui)) = (owner.upgrade(), main.upgrade()) else {
                    return;
                };
                let ok = match rx.try_recv() {
                    Ok(()) => true,
                    Err(std::sync::mpsc::TryRecvError::Empty)
                        if start.elapsed() < Duration::from_secs(5) =>
                    {
                        return;
                    }
                    _ => false,
                };
                ctl.desktop_start.stop();
                ui.window().set_minimized(false);
                if let Err(e) = ctl.open_desktop(&ui, release.take().filter(|_| ok), use_preview) {
                    ctl.status(&ui, &format!("无法启动桌面编辑器：{e}"));
                } else if !ok && let Some(session) = ctl.desktop.borrow().as_ref() {
                    session.notify("无法自动显示桌面，请手动收起遮挡窗口。");
                }
            });
    }

    fn open_desktop(
        self: &Rc<Self>,
        ui: &SettingsCenter,
        shell: Option<std::sync::mpsc::Sender<()>>,
        use_preview: bool,
    ) -> Result<(), Box<dyn std::error::Error>> {
        // 进入编辑前先同步磁盘最新状态（如刚在日常桌面锁定/解锁组件但热重载尚未防抖触发）
        if self.state.borrow().file.pending_count() == 0
            && let Ok(disk) = AppConfig::load(&self.path)
        {
            self.state.borrow_mut().file.accept_external(disk);
        }
        let (mut draft, original, persona_name, extras, devices, preview_theme_delta) = {
            let state = self.state.borrow();
            let cfg = &state.file.config;
            let persona_name = cfg
                .personas()
                .current()
                .map_or_else(|| "微光".into(), |p| p.name.clone());
            let md = self.material_draft.borrow();
            let previewing = md.preset.is_some()
                || md.imported.is_some()
                || md.local.is_some()
                || md.follow.is_some();
            let (preview_widgets, delta) = if use_preview && previewing {
                let next = md.preview(cfg);
                let delta = super::materials::Delta::between(cfg, &next, md.local.is_some());
                (next.widgets, (!delta.empty()).then_some(delta))
            } else {
                (cfg.widgets.clone(), None)
            };
            (
                preview_widgets,
                cfg.widgets.clone(),
                persona_name,
                widget_edit::WidgetExtras::from_config(cfg),
                state.wireless_devices.clone(),
                delta,
            )
        };
        let ed = DesktopEditor::new()?;
        let saved_locks: Vec<bool> = (0..draft.slot_count())
            .map(|i| draft.card(i).locked)
            .collect();
        let lock_overridden = vec![false; draft.slot_count()];
        let mut history = History::default();
        let restore_prior = self
            .desktop_restore
            .borrow()
            .as_ref()
            .filter(|(_, current)| *current == original)
            .map(|(prior, _)| prior.clone());
        // 进入桌面编辑模式时默认全部解锁，退出时对未手动改写锁态的组件恢复进入前的锁定状态。
        for i in 0..draft.slot_count() {
            draft.card_mut(i).locked = false;
        }
        if let Some(mut prior) = restore_prior {
            for i in 0..prior.slot_count() {
                prior.card_mut(i).locked = false;
            }
            history.record_state(
                (prior, lock_overridden.clone(), Some(extras.clone())),
                (&draft, &lock_overridden, Some(&extras)),
                "restore",
                0,
            );
        }
        ed.set_dark(ui.global::<Theme>().get_dark_mode());
        // 默认采用图 1 深色半透明 HUD 风格（支持面板内独立切换深浅，不影响真实桌面组件）
        ed.set_hud_dark(true);
        ed.set_accent(ui.global::<Theme>().get_accent_index());
        ed.set_event_name(draft.countdown_title.as_str().into());
        ed.set_event_date(draft.countdown_target_date.as_str().into());

        let media_shared = Arc::new(Mutex::new(LiveMediaState::default()));
        #[cfg(not(test))]
        let smtc = {
            let shared = Arc::clone(&media_shared);
            lumi_island::SmtcMonitor::new(move |ev| {
                if let Ok(mut st) = shared.lock() {
                    match ev {
                        LumiEvent::MediaUpdated(m) => {
                            st.media = m;
                            st.revision = st.revision.wrapping_add(1);
                        }
                        LumiEvent::MediaProgressUpdated(p) => {
                            st.progress = p;
                            st.revision = st.revision.wrapping_add(1);
                        }
                        _ => {}
                    }
                }
            })
            .ok()
        };

        let init_surface_size = [640u32, 460u32];
        let (prev_cpu_idle, prev_cpu_total) = read_cpu_times().unwrap_or((0, 0));
        let mem_pct = read_memory_load_pct();
        let mem_history = if mem_pct.is_finite() {
            vec![mem_pct]
        } else {
            Vec::new()
        };
        let now_key = time_key(unsafe { GetLocalTime() }, draft.seconds_visible());

        let mut session = Session {
            satellites: Vec::new(),
            last_light: None,
            wallpaper_generation: 0,
            trial: None,
            _shell: shell,
            #[cfg(not(test))]
            _smtc: smtc,
            original,
            saved_locks,
            lock_overridden,
            history,
            view: None,
            dock_monitor: None,
            dock_offset: [0.0, 0.0],
            displays: vec![],
            draft,
            persona_name,
            original_extras: extras.clone(),
            draft_extras: extras,
            preview_theme_delta,
            editor: ed.clone_strong(),
            surface: OffscreenSurface::new(init_surface_size[0], init_surface_size[1])?,
            surface_size: init_surface_size,
            screen: [1.; 2],
            work: RECT::default(),
            full: RECT::default(),
            dpi: 0,
            positions: [Area::default(); layout::CAPACITY],
            blocks: vec![],
            timer: Timer::default(),
            feedback: Timer::default(),
            last_time_key: now_key,
            cpu_pct: f32::NAN,
            mem_pct,
            cpu_history: Vec::with_capacity(HISTORY_CAP),
            mem_history,
            prev_cpu_idle,
            prev_cpu_total,
            last_sys_poll: None,
            weather: load_cached_weather(),
            devices,
            media_shared,
            last_media_rev: 0,
        };
        let ctl = Rc::downgrade(self);
        let main = ui.as_weak();
        ed.on_action(move |action, n| {
            let Some(ctl) = ctl.upgrade() else { return };
            let mut active = ctl.desktop.borrow_mut();
            let Some(s) = active.as_mut() else { return };
            if action == "request-close" {
                if s.editor.get_busy() {
                    return;
                }
                if s.trial.is_some() {
                    s.action("discard-plan", 0);
                    return;
                }
                s.cancel_gesture();
                if s.finalized_draft() != s.original || s.draft_extras != s.original_extras {
                    s.prompt(1);
                } else if let Some(ui) = main.upgrade() {
                    drop(active);
                    ctl.end_desktop(&ui, true);
                }
                return;
            }
            s.action(&action, n);
        });
        let ctl = Rc::downgrade(self);
        ed.on_place(move |n, x, y, gx, gy| {
            if let Some(ctl) = ctl.upgrade()
                && let Some(s) = ctl.desktop.borrow_mut().as_mut()
            {
                if n == DOCK_DRAG_ID {
                    s.place_dock([x, y], [gx, gy]);
                } else {
                    s.place(n as usize, [x, y], [gx, gy]);
                }
            }
        });
        let ctl = Rc::downgrade(self);
        ed.on_drag_preview(move |n, x, y, gx, gy| {
            if let Some(ctl) = ctl.upgrade()
                && let Ok(active) = ctl.desktop.try_borrow()
                && let Some(s) = active.as_ref()
            {
                if n == DOCK_DRAG_ID {
                    s.preview_dock_drag([x, y], [gx, gy]);
                } else {
                    s.preview_drag(n as usize, [x, y], [gx, gy]);
                }
            }
        });
        let ctl = Rc::downgrade(self);
        ed.on_resize(move |n, size| {
            if let Some(ctl) = ctl.upgrade()
                && let Some(s) = ctl.desktop.borrow_mut().as_mut()
                && (n as usize) < s.draft.slot_count()
            {
                if s.trial.is_some()
                    || s.editor.get_busy()
                    || s.editor.get_prompt() != 0
                    || s.draft.card(n as usize).locked
                {
                    return;
                }
                let old = s.draft.clone();
                let old_locks = s.lock_overridden.clone();
                let value = if (97..=103).contains(&size) {
                    100
                } else {
                    size.clamp(60, 180) as u32
                };
                if n == 0 {
                    s.draft.clock_scale = value
                } else {
                    s.draft.card_mut(n as usize).scale = value
                }
                s.history.record_state(
                    (old, old_locks, Some(s.draft_extras.clone())),
                    (&s.draft, &s.lock_overridden, Some(&s.draft_extras)),
                    "resize",
                    n as usize,
                );
                s.refresh(Some(n as usize));
            }
        });
        let ctl = Rc::downgrade(self);
        let main = ui.as_weak();
        ed.on_finish(move |save| {
            let (Some(ctl), Some(ui)) = (ctl.upgrade(), main.upgrade()) else {
                return;
            };
            if ui.global::<Settings>().get_form_busy() {
                return;
            }
            if !save {
                ctl.end_desktop(&ui, true);
                return;
            }
            let change = {
                let mut active = ctl.desktop.borrow_mut();
                let Some(s) = active.as_mut() else { return };
                if s.trial.is_some() {
                    s.notify("请先应用或返回布局预览");
                    return;
                }
                if let Some(index) = s.draft.instances.iter().position(|x| {
                    x.kind == 3
                        && !x.target.trim().is_empty()
                        && widgets::days_until(x.target.trim()).is_none()
                }) {
                    s.editor.set_selected((layout::COUNT + index) as i32);
                    s.refresh(None);
                    s.notify("请填写有效的倒数日日期");
                    return;
                }
                let date = s.draft.countdown_target_date.trim();
                if !date.is_empty() && widgets::days_until(date).is_none() {
                    s.editor.set_selected(3);
                    s.notify("请输入有效日期，例如 2027-01-01。");
                    return;
                }
                let finalized = s.finalized_draft();
                let Ok(merged) = widget_edit::merge(
                    &s.original,
                    &finalized,
                    &ctl.state.borrow().file.config.widgets,
                ) else {
                    s.notify("同一项已在其他窗口更改，请撤销该项或取消后重试。");
                    return;
                };
                let extras = (s.original_extras != s.draft_extras)
                    .then(|| Box::new((s.original_extras.clone(), s.draft_extras.clone())));
                let theme_delta = s.preview_theme_delta.clone();
                if let Some(delta) = theme_delta.as_ref() {
                    ctl.material_pending.replace(Some(delta.clone()));
                }
                s.set_busy(true);
                Change::DesktopEdit {
                    widgets: Box::new(merged),
                    extras,
                    theme_delta,
                }
            };
            ctl.submit_form(&ui, change, super::forms::Form::Desktop);
        });
        let weak = ed.as_weak();
        ed.window().on_close_requested(move || {
            if let Some(ed) = weak.upgrade() {
                ed.invoke_action("request-close".into(), 0)
            }
            slint::CloseRequestResponse::KeepWindowShown
        });
        let ctl = Rc::downgrade(self);
        session
            .timer
            .start(TimerMode::Repeated, Duration::from_millis(500), move || {
                let Some(ctl) = ctl.upgrade() else { return };
                let mut active = ctl.desktop.borrow_mut();
                let Some(s) = active.as_mut() else { return };
                let moved = s.sync_bounds();
                if s.editor.get_hud_mode() == 0 {
                    let dark = !theme::is_apps_light_theme();
                    s.editor.set_dark(dark);
                    s.editor.set_hud_dark(dark);
                }
                for v in &s.satellites {
                    v.editor.set_hud_dark(s.editor.get_hud_dark());
                }
                // 复用已有轮询，睡眠恢复和 Windows 应用明暗变化也能刷新静态卡片。
                if s.last_light != Some(s.desktop_light()) {
                    s.refresh(None);
                    return;
                }

                // 静态壁纸预烘焙完成时立即重绘全部卡片，保证玻璃/云母折射与真实桌面一致。
                if !lumi_render::wallpaper::has_live_wallpaper() {
                    let current = s.displays.iter().fold(0u64, |v, m| {
                        v.rotate_left(7) ^ lumi_render::wallpaper::monitor_generation(m.area, m.dpi)
                    });
                    if current != lumi_render::wallpaper::LOADING_GENERATION
                        && current != s.wallpaper_generation
                    {
                        s.wallpaper_generation = current;
                        s.refresh(None);
                        return;
                    }
                }

                if moved {
                    s.refresh(None);
                    return;
                }

                let now_inst = Instant::now();
                let mut dirty_kinds = [false; layout::COUNT];

                // 时间变化：实时更新时钟与跨日日历/倒数日
                let cur_key = time_key(unsafe { GetLocalTime() }, s.draft.seconds_visible());
                if cur_key != s.last_time_key {
                    let day_changed = cur_key[..3] != s.last_time_key[..3];
                    s.last_time_key = cur_key;
                    if s.draft.shows(0) {
                        dirty_kinds[0] = true;
                    }
                    if day_changed {
                        dirty_kinds[3] = true;
                        dirty_kinds[4] = true;
                    }
                }

                // 实时 CPU / 内存采样
                if s.draft.shows(2) && s.poll_system_metrics(now_inst, false) {
                    dirty_kinds[2] = true;
                }

                // 实时外设电量同步
                if s.draft.shows(6) {
                    let latest_devices = ctl.state.borrow().wireless_devices.clone();
                    if latest_devices != s.devices {
                        s.devices = latest_devices;
                        dirty_kinds[6] = true;
                    }
                }

                // 实时音乐会话同步
                if s.draft.shows(1)
                    && let Ok(m) = s.media_shared.lock()
                    && m.revision != s.last_media_rev
                {
                    s.last_media_rev = m.revision;
                    dirty_kinds[1] = true;
                }

                if dirty_kinds.iter().any(|&d| d) {
                    s.refresh_where(|_, kind| kind < layout::COUNT && dirty_kinds[kind]);
                }
            });
        session.sync_bounds();
        if session.dpi == 0 {
            return Err("未找到显示器".into());
        }
        session.refresh(None);
        ed.show()?;
        session.dpi = 0;
        session.sync_bounds();
        *self.desktop.borrow_mut() = Some(session);
        ui.hide()?;
        Ok(())
    }

    pub(super) fn end_desktop(&self, ui: &SettingsCenter, close: bool) {
        if !close {
            if let Some(s) = self.desktop.borrow().as_ref() {
                s.set_busy(false);
                s.notify("保存失败，草稿已保留，请重试。");
            }
            return;
        }
        if let Some(s) = self.desktop.borrow_mut().take() {
            // 仅成功完成编辑才保留上一版，取消不覆盖已有恢复点。
            let finalized = s.finalized_draft();
            if s.editor.get_busy() && s.original != finalized {
                let saved = self.state.borrow().file.config.widgets.clone();
                if let Ok(prior) = widget_edit::merge(&finalized, &s.original, &saved) {
                    self.desktop_restore.replace(Some((prior, saved)));
                }
            }
            s.timer.stop();
            s.feedback.stop();
            let _ = ui.show();
            ui.window().set_minimized(false);
            let _ = s.editor.hide();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_editor_cancel_conflict_retry_and_reload() {
        use std::os::windows::fs::OpenOptionsExt;
        let _win = super::super::tests::test_settings_window();
        let ui = SettingsCenter::new().unwrap();
        let mut cfg = AppConfig::default();
        cfg.widgets.enabled = true;
        cfg.widgets.clock_enabled = false;
        assert!(!cfg.widgets.switches().contains(&true));
        let path = std::env::temp_dir().join(format!(
            "lumi-editor-{}-{}.toml",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        cfg.save(&path).unwrap();
        let ctl = Controller::new(cfg.clone(), path.clone(), MessageHost::new().unwrap());
        ui.show().unwrap();
        let start = || {
            ctl.open_desktop(&ui, None, false).unwrap();
            ctl.desktop.borrow().as_ref().unwrap().editor.clone_strong()
        };
        let wait = || {
            let start = Instant::now();
            while ui.global::<Settings>().get_form_busy() {
                assert!(start.elapsed() < Duration::from_secs(8));
                std::thread::sleep(Duration::from_millis(20));
                slint::platform::update_timers_and_animations();
            }
        };
        let edit_clock = |ed: &DesktopEditor| {
            ed.invoke_action("toggle".into(), 0);
            ed.invoke_action("select".into(), 0);
            ed.invoke_action("seconds".into(), 1);
            ed.invoke_action("material".into(), 11);
            ed.invoke_action("card-theme".into(), 2);
            ed.invoke_action("global-theme".into(), 1);
            ed.invoke_action("size-class".into(), 2);
            ed.invoke_action("variant".into(), 2);
            ed.invoke_action("card-glass".into(), 80);
            ed.invoke_action("global-glass".into(), 48);
            ed.invoke_action("weather-temp".into(), 1);
            ed.invoke_place(0, 120., 80., 0., 0.);
            ed.invoke_resize(0, 180);
            ed.invoke_action("lock".into(), 0);
            let card = ctl.desktop.borrow().as_ref().unwrap().draft.card(0).clone();
            ed.invoke_place(0, 420., 320., 0., 0.);
            ed.invoke_resize(0, 60);
            let active = ctl.desktop.borrow();
            let draft = &active.as_ref().unwrap().draft;
            assert_eq!(draft.card(0), &card);
            assert_eq!(draft.clock_scale, 180);
            assert_eq!(
                draft.card(0).size_class,
                Some(layout::WidgetSizeClass::Wide)
            );
            assert_eq!(draft.card(0).style_variant.as_deref(), Some("swiss_analog"));
            assert_eq!(draft.card(0).glass_intensity, Some(80));
            assert_eq!(draft.card(0).theme_mode.as_deref(), Some("dark"));
            assert_eq!(draft.theme_mode, "light");
            assert_eq!(
                active.as_ref().unwrap().draft_extras.glass_blur_strength,
                48
            );
            assert_eq!(
                active.as_ref().unwrap().draft_extras.weather_temp_unit,
                "fahrenheit"
            );
            draft.clone()
        };
        let original = std::fs::read(&path).unwrap();
        let ed = start();
        let edited = edit_clock(&ed);
        ed.invoke_action("undo".into(), 0);
        assert!(!ctl.desktop.borrow().as_ref().unwrap().draft.card(0).locked);
        ed.invoke_action("redo".into(), 0);
        assert_eq!(ctl.desktop.borrow().as_ref().unwrap().draft, edited);
        ed.invoke_action("request-close".into(), 0);
        assert_eq!(ed.get_prompt(), 1);
        ed.invoke_action("prompt".into(), 0);
        assert_eq!(ctl.desktop.borrow().as_ref().unwrap().draft, edited);
        ed.invoke_finish(false);
        assert!(ctl.desktop.borrow().is_none());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert_eq!(AppConfig::load(&path).unwrap().widgets, cfg.widgets);
        let ed = start();
        let expected = edit_clock(&ed);
        // 只锁定本次测试文件，允许读取但禁止写入和原子替换。
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        ed.invoke_finish(true);
        wait();
        drop(lock);
        assert!(!ed.get_busy());
        assert_eq!(ctl.desktop.borrow().as_ref().unwrap().draft, expected);
        assert_eq!(std::fs::read(&path).unwrap(), original);
        ed.invoke_finish(true);
        wait();
        assert!(ctl.desktop.borrow().is_none());
        let mut cfg = AppConfig::load(&path).unwrap();
        assert_eq!(cfg.widgets, expected);
        assert_eq!(cfg.widgets.card(0).material, "borderless");
        assert!(cfg.widgets.card(0).center.is_some());
        cfg.widgets.enabled = false;
        cfg.save(&path).unwrap();
        cfg = AppConfig::load(&path).unwrap();
        assert!(cfg.widgets.clock_enabled);
        cfg.widgets.enabled = true;
        cfg.save(&path).unwrap();
        assert_eq!(AppConfig::load(&path).unwrap().widgets, expected);
        let ed = start();
        assert!(ed.get_can_undo());
        ed.invoke_action("undo".into(), 0);
        assert!(!ctl.desktop.borrow().as_ref().unwrap().draft.clock_enabled);
        ed.invoke_action("redo".into(), 0);
        ed.invoke_action("toggle".into(), 7);
        ed.invoke_action("select".into(), 7);
        ed.invoke_place(7, 240., 140., 0., 0.);
        ed.invoke_resize(7, 125);
        ed.invoke_action("lock".into(), 7);
        ed.invoke_resize(7, 150);
        let mut disk = cfg.clone();
        disk.widgets.calendar_enabled = true;
        disk.widgets.card_mut(7).scale = 150;
        disk.save(&path).unwrap();
        ed.invoke_finish(true);
        wait();
        assert!(!ed.get_busy());
        assert!(ctl.desktop.borrow().is_some());
        assert!(AppConfig::load(&path).unwrap().widgets.calendar_enabled);
        disk.widgets.card_mut(7).scale = cfg.widgets.card(7).scale;
        disk.general.autostart = !disk.general.autostart;
        disk.save(&path).unwrap();
        ed.invoke_finish(true);
        wait();
        assert!(ctl.desktop.borrow().is_none());
        let saved = AppConfig::load(&path).unwrap();
        assert!(saved.widgets.todo_enabled && saved.widgets.calendar_enabled);
        assert_eq!(saved.general.autostart, disk.general.autostart);
        assert!(saved.widgets.card(7).center.is_some());
        assert_eq!(saved.widgets.card(7).scale, 125);
        ui.hide().unwrap();
        std::fs::remove_file(path.with_extension("widgets.lock")).unwrap();
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn desktop_editor_toolbar_moves_without_losing_actions() {
        use slint::platform::{PointerEventButton, WindowEvent};
        let win = super::super::tests::test_settings_window();
        let ed = DesktopEditor::new().unwrap();
        let action = Rc::new(std::cell::RefCell::new(None));
        let sink = action.clone();
        ed.on_action(move |key, value| {
            sink.replace(Some((key.to_string(), value)));
        });
        ed.show().unwrap();
        win.set_size(PhysicalSize::new(1260, 760));
        let frame = |name: &str| {
            slint::platform::update_timers_and_animations();
            let mut pixels = vec![slint::Rgb8Pixel::default(); 1260 * 760];
            ed.window().request_redraw();
            win.draw_if_needed(|renderer| {
                renderer.render(&mut pixels, 1260);
            });
            super::super::tests::capture_persona_frame(name, 1260, 760, &pixels);
        };
        let drag = |start: (f32, f32), end: (f32, f32)| {
            let button = PointerEventButton::Left;
            let position = slint::LogicalPosition::new(start.0, start.1);
            ed.window()
                .dispatch_event(WindowEvent::PointerMoved { position });
            ed.window()
                .dispatch_event(WindowEvent::PointerPressed { position, button });
            let position = slint::LogicalPosition::new(end.0, end.1);
            ed.window()
                .dispatch_event(WindowEvent::PointerMoved { position });
            ed.window()
                .dispatch_event(WindowEvent::PointerReleased { position, button });
        };
        frame("toolbar-before");
        // 拖动手柄后点击新位置的添加按钮，旧位置此时应当透出画布。
        drag((630., 640.), (550., 520.));
        frame("toolbar-moved");
        drag((190., 599.), (190., 599.));
        assert_eq!(action.take(), Some(("select".into(), -3)));
        ed.set_prompt(1);
        frame("toolbar-confirm");
        drag((190., 599.), (190., 599.));
        assert!(action.take().is_none());
        ed.hide().unwrap();
    }

    #[test]
    fn desktop_editor_renders_real_cards() {
        use slint::platform::{
            Platform, WindowAdapter,
            software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
        };
        // 每个编辑窗口都需要独立渲染目标，避免共用测试窗口掩盖整屏消失问题。
        struct TestScreens(Rc<std::cell::RefCell<Vec<Rc<MinimalSoftwareWindow>>>>);
        impl Platform for TestScreens {
            fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
                let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
                self.0.borrow_mut().push(window.clone());
                Ok(window)
            }
        }
        let windows = Rc::new(std::cell::RefCell::new(Vec::new()));
        slint::platform::set_platform(Box::new(TestScreens(windows.clone()))).unwrap();
        let ed = DesktopEditor::new().unwrap();
        let _ = ed.window();
        let win = windows.borrow()[0].clone();
        let mut draft = DesktopWidgets {
            enabled: true,
            ..Default::default()
        };
        for i in 0..layout::COUNT {
            draft.toggle(i, true)
        }
        draft.card_mut(0).size_class = Some(layout::WidgetSizeClass::Wide);
        draft.card_mut(4).size_class = Some(layout::WidgetSizeClass::Square);
        let mut s = Session {
            satellites: Vec::new(),
            last_light: None,
            wallpaper_generation: 0,
            trial: None,
            _shell: None,
            original: draft.clone(),
            saved_locks: vec![],
            lock_overridden: vec![],
            history: History::default(),
            view: None,
            dock_monitor: None,
            dock_offset: [0.0, 0.0],
            displays: vec![],
            draft,
            persona_name: "微光".into(),
            original_extras: widget_edit::WidgetExtras::from_config(&AppConfig::default()),
            draft_extras: widget_edit::WidgetExtras::from_config(&AppConfig::default()),
            preview_theme_delta: None,
            editor: ed.clone_strong(),
            surface: OffscreenSurface::new(640, 460).unwrap(),
            surface_size: [640, 460],
            screen: [1260., 760.],
            work: RECT::default(),
            full: RECT::default(),
            dpi: 96,
            positions: [Area::default(); layout::CAPACITY],
            blocks: vec![
                Area {
                    x: 536.,
                    y: 0.,
                    w: 188.,
                    h: 44.,
                },
                Area {
                    x: 230.,
                    y: 660.,
                    w: 800.,
                    h: 100.,
                },
            ],
            timer: Timer::default(),
            feedback: Timer::default(),
            last_time_key: [0; 6],
            cpu_pct: 23.0,
            mem_pct: 48.0,
            cpu_history: vec![12.0, 18.0, 23.0],
            mem_history: vec![45.0, 47.0, 48.0],
            prev_cpu_idle: 0,
            prev_cpu_total: 0,
            last_sys_poll: None,
            weather: None,
            devices: vec![],
            media_shared: Arc::new(Mutex::new(LiveMediaState::default())),
            last_media_rev: 0,
        };
        ed.set_dark(true);
        ed.set_hud_dark(true);
        s.refresh(None);
        for expected in [
            "liquid_glass",
            "acrylic",
            "mica",
            "solid",
            "metal",
            "paper",
            "obsidian",
            "borderless",
            "glass",
        ] {
            s.action("cycle", 2);
            assert_eq!(s.draft.card(2).material, expected);
        }
        s.action("global", 9);
        assert_eq!(s.draft.card(2).material, "glass");
        s.action("follow-all", 0);
        assert!(s.draft.cards.iter().all(|c| c.material == "follow"));
        s.action("global", 8);
        assert_eq!(s.draft.material, "metal");
        s.action("ambient", 1);
        assert!(s.draft.ambient);
        s.action("clock", 4);
        assert_eq!(s.draft.clock_style, "serif");
        ed.show().unwrap();
        for (w, h, id) in [
            (1260, 760, -1),
            (860, 610, -3),
            (860, 610, 0),
            (1260, 760, 7),
            (1260, 760, 8),
        ] {
            win.set_size(PhysicalSize::new(w, h));
            s.screen = [w as f32, h as f32];
            s.action("select", id);
            if id == -1 {
                ed.set_clean(true);
                s.action("preview", -1);
                assert_eq!(
                    s.positions[..layout::COUNT],
                    layout::layout(&s.draft, s.screen, &s.blocks)
                );
                ed.set_clean(false);
                s.action("preview", -1);
            }
            if id == 7 {
                ed.set_task_text("验证草稿".into());
                s.action("add", 0);
                s.action("done", 0);
                assert!(s.draft.todos[0].done);
            }
            let mut pixels = vec![slint::Rgb8Pixel::default(); (w * h) as usize];
            ed.window().request_redraw();
            win.draw_if_needed(|renderer| {
                renderer.render(&mut pixels, w as usize);
            });
            assert!(pixels.iter().any(|p| p.r > 32));
            super::super::tests::capture_persona_frame(&format!("desktop-{id}"), w, h, &pixels);
        }
        // 模拟负坐标副屏，验证两个窗口共享草稿和历史，断开时仅临时回退。
        let display = |left, primary, name: &str| {
            let work = RECT {
                left,
                top: 0,
                right: left + 1260,
                bottom: 760,
            };
            lumi_core::display::Monitor {
                handle: Default::default(),
                area: work,
                work,
                dpi: if primary { 96 } else { 144 },
                primary,
                name: name.into(),
                physical_displays: vec![],
                shared_seams: vec![],
            }
        };
        s.displays = vec![display(0, true, "A"), display(-1260, false, "B")];
        s.work = s.displays[0].work;
        s.draft.card_mut(8).monitor = Some("B".into());
        s.refresh(None);
        assert_eq!(s.positions[8].w, 0.);
        assert!(s.positions[0].w > 0.);
        s.draft.card_mut(5).monitor = Some("B".into());
        s.sync_satellites(true);
        s.refresh(None);
        let other = s.satellites[0].canvas().editor;
        let second = windows.borrow()[1].clone();
        let capture = |label: &str| {
            let mut pixels = vec![slint::Rgb8Pixel::default(); 1260 * 760];
            other.window().request_redraw();
            second.draw_if_needed(|renderer| {
                renderer.render(&mut pixels, 1260);
            });
            assert!(pixels.iter().any(|p| p.r > 32));
            super::super::tests::capture_persona_frame(label, 1260, 760, &pixels);
        };
        assert!(other.get_local_inspector() && !ed.get_local_inspector());
        capture("desktop-secondary-before");
        let visible = |ed: &DesktopEditor, i| ed.get_tiles().row_data(i).unwrap().wide > 0.;
        assert!(visible(&other, 5) && visible(&other, 8) && !visible(&ed, 8));
        let before = s.draft.clone();
        s.preview_drag(8, [940., 120.], [20., 15.]);
        assert!(ed.get_ghost().active);
        s.cancel_gesture();
        assert!(!ed.get_ghost().active);
        assert_eq!(s.draft, before);
        s.drop_on_screen(8, [940., 120.], [20., 15.]);
        assert!(ed.get_local_inspector() && !other.get_local_inspector());
        capture("desktop-secondary-after");
        assert!(visible(&ed, 8) && visible(&other, 5) && !visible(&other, 8));
        assert_eq!(s.draft.card(8).monitor.as_deref(), Some("A"));
        assert_eq!(s.draft.card(5), before.card(5));
        let moved = s.draft.clone();
        s.drop_on_screen(8, [-700., 150.], [20., 15.]);
        assert!(visible(&other, 8) && visible(&other, 5) && !visible(&ed, 8));
        let back = s.draft.clone();
        s.action("view", 2);
        assert_eq!(s.work, s.displays[0].work);
        s.action("prompt", 4);
        assert_eq!(ed.get_reset_count(), 2);
        assert_eq!(other.get_prompt(), 4);
        s.action("reset", 4);
        assert_eq!(s.draft.card(8).center, None);
        assert_eq!(s.draft.card(8).monitor.as_deref(), Some("B"));
        assert_eq!(s.draft.card(0), back.card(0));
        s.action("undo", 0);
        assert_eq!(s.draft, back);
        s.action("undo", 0);
        assert_eq!(s.draft, moved);
        s.action("redo", 0);
        assert_eq!(s.draft, back);
        s.action("undo", 0);
        s.action("undo", 0);
        assert_eq!(s.draft, before);
        s.view = None;
        s.satellites.clear();
        s.draft.card_mut(5).monitor = None;
        let secondary = s.displays.pop().unwrap();
        s.refresh(None);
        assert!(s.positions[8].w > 0.);
        assert_eq!(s.draft.card(8).monitor.as_deref(), Some("B"));
        s.work = secondary.work;
        s.displays.push(secondary);
        s.refresh(None);
        assert!(s.positions[8].w > 0.);
        assert_eq!(s.positions[0].w, 0.);
        assert!(s.original.todos.is_empty());
        let original = s.draft.clone();
        s.action("select", -3);
        ed.set_plan_name("我的日常".into());
        s.action("save-plan", 0);
        assert_eq!(ed.get_plans().row_count(), 1);
        s.action("try-plan", 0);
        assert!(ed.get_trial());
        s.action("discard-plan", 0);
        assert_eq!(s.draft.switches(), original.switches());
        s.action("duplicate", 7);
        assert_eq!(ed.get_selected(), layout::COUNT as i32);
        ed.set_task_text("独立清单".into());
        s.action("add", 0);
        assert_eq!(s.draft.todos, original.todos);
        assert_eq!(s.draft.instances[0].todos.len(), original.todos.len() + 1);
        s.action("undo", 0);
        assert_eq!(s.draft.instances[0].todos, original.todos);
        let previous = s.draft_extras.clone();
        s.action(
            "weather-temp",
            i32::from(previous.weather_temp_unit != "fahrenheit"),
        );
        let weather = s.draft_extras.clone();
        s.action("day-night", i32::from(!previous.auto_day_night_theme));
        let daytime = s.draft_extras.clone();
        s.action("dev-offline", i32::from(!previous.devices_show_offline));
        s.action("undo", 0);
        assert_eq!(s.draft_extras, daytime);
        s.action("undo", 0);
        assert_eq!(s.draft_extras, weather);
        s.action("undo", 0);
        assert_eq!(s.draft_extras, previous);
        s.action("redo", 0);
        assert_eq!(s.draft_extras, weather);

        // 验证需求 1（主工具栏跨屏拖动与钳制）、需求 3（快捷切屏同步焦点与工具栏）及需求 4（关闭组件状态同步与撤销）
        s.displays = vec![display(0, true, "A"), display(-1260, false, "B")];
        s.work = s.displays[0].work;
        s.view = None;
        s.dock_monitor = None;
        s.dock_offset = [0.0, 0.0];
        s.sync_satellites(true);
        s.refresh(None);
        let other = s.satellites[0].canvas().editor;
        assert!(!ed.get_dock_hidden() && !other.get_dock_on_satellite());

        // 跨屏拖动主工具栏到负坐标混合 DPI 副屏 B，验证幽灵预览与松手落屏钳制
        s.preview_dock_drag([-200., 500.], [100., 5.]);
        assert!(other.get_dock_ghost_active());
        s.place_dock([-200., 500.], [100., 5.]);
        assert!(!other.get_dock_ghost_active());
        assert_eq!(s.dock_monitor.as_deref(), Some("B"));
        assert!(ed.get_dock_hidden() && other.get_dock_on_satellite());

        // 超出屏幕边界松手应钳制在目标屏可见区域内
        s.place_dock([-5000., 5000.], [100., 5.]);
        let dst_b = screens::size(s.displays[1].work, s.displays[1].dpi, [1., 1.]);
        let [dock_w_b, dock_h_b] = Session::dock_size(dst_b);
        let final_x = (dst_b[0] - dock_w_b) / 2.0 + s.dock_offset[0];
        let final_y = dst_b[1] - dock_h_b - 16.0 + s.dock_offset[1];
        assert!(final_x >= 4.0 && final_x + dock_w_b <= dst_b[0] - 4.0 + 0.01);
        assert!(final_y >= 4.0 && final_y + dock_h_b <= dst_b[1] - 4.0 + 0.01);

        // 双击归位重置偏移
        s.action("dock-reset", 0);
        assert_eq!(s.dock_offset, [0.0, 0.0]);

        // 快捷切屏同步 view_screen、工具栏与布局面板归属（保留 s.work 不变）
        s.action("select", -3);
        s.action("view", 2);
        assert_eq!(s.work, s.displays[0].work);
        assert_eq!(s.view.as_deref(), Some("B"));
        assert_eq!(s.dock_monitor.as_deref(), Some("B"));
        assert_eq!(ed.get_view_screen(), 2);
        assert!(other.get_local_inspector() && !ed.get_local_inspector());

        // 关闭选中组件：立即移除画布帧、清空选中态并关闭专有工具栏，撤销可恢复
        s.action("view", 1);
        s.draft.toggle(0, true);
        s.refresh(None);
        s.action("select", 0);
        assert_eq!(ed.get_selected(), 0);
        assert!(ed.get_tiles().row_data(0).unwrap().active);
        s.action("toggle", 0);
        assert!(!s.draft.slots()[0]);
        assert_eq!(ed.get_selected(), -1);
        let closed_tile = ed.get_tiles().row_data(0).unwrap();
        assert!(!closed_tile.active && closed_tile.wide == 0.0);
        s.action("undo", 0);
        assert!(s.draft.slots()[0]);
        let restored_tile = ed.get_tiles().row_data(0).unwrap();
        assert!(restored_tile.active && restored_tile.wide > 0.0);

        // 显式指定输出目录时才生成展示图。只用测试数据和不折射壁纸的纸张材质。
        if let Some(dir) = std::env::var_os("LUMI_WIDGET_GALLERY") {
            use layout::WidgetSizeClass::{Medium, Square};
            s.displays.clear();
            s.blocks.clear();
            s.work = RECT::default();
            s.full = RECT::default();
            s.dpi = 192;
            s.screen = [1152., 432.];
            s.draft = DesktopWidgets {
                enabled: true,
                material: "paper".into(),
                todos: [
                    "整理旅行照片",
                    "挑选周末的书",
                    "给绿植浇水",
                    "傍晚去湖边散步",
                ]
                .into_iter()
                .enumerate()
                .map(|(i, text)| layout::Todo {
                    text: text.into(),
                    done: i == 0,
                })
                .collect(),
                ..Default::default()
            };
            for i in 0..layout::COUNT {
                s.draft.toggle(i, false);
            }
            for (i, size, x, y) in [
                (4, Square, 208., 216.),
                (0, Medium, 576., 124.),
                (2, Medium, 576., 308.),
                (7, Square, 944., 216.),
            ] {
                s.draft.toggle(i, true);
                let card = s.draft.card_mut(i);
                card.material = "paper".into();
                card.size_class = Some(size);
                card.center = Some([(x * 10000. / 1152.) as i32, (y * 10000. / 432.) as i32]);
            }
            s.cpu_history = vec![18., 32., 26., 44., 37., 56., 35., 29., 41., 22., 24., 23.];
            s.mem_history = vec![40., 43., 48., 41., 46., 48., 52., 47., 49., 46., 48., 48.];
            ed.set_clean(true);
            ed.set_selected(-1);
            ed.set_satellite(true);
            win.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
                scale_factor: 2.,
            });
            win.set_size(PhysicalSize::new(2304, 864));
            for mode in ["light", "dark"] {
                s.draft.theme_mode = mode.into();
                s.refresh(None);
                let pixels = ed.window().take_snapshot().unwrap();
                image::save_buffer(
                    std::path::PathBuf::from(&dir).join(format!("desktop-widgets-{mode}.png")),
                    pixels.as_bytes(),
                    pixels.width(),
                    pixels.height(),
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
        }
        ed.hide().unwrap();
    }

    #[test]
    fn desktop_editor_auto_unlocks_restores_on_exit_and_edits_card_ambient() {
        let _win = super::super::tests::test_settings_window();
        let ui = SettingsCenter::new().unwrap();
        let mut cfg = AppConfig::default();
        cfg.widgets.enabled = true;
        cfg.widgets.clock_enabled = true;
        cfg.widgets.lyric_card_enabled = true;
        cfg.widgets.cards[0].locked = true;
        cfg.widgets.cards[1].locked = false;
        let dup = cfg.widgets.duplicate(0).unwrap();
        cfg.widgets.card_mut(dup).locked = true;
        let path = std::env::temp_dir().join(format!(
            "lumi-editor-unlock-{}-{}.toml",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        cfg.save(&path).unwrap();
        let ctl = Controller::new(cfg.clone(), path.clone(), MessageHost::new().unwrap());
        ui.show().unwrap();
        let wait = || {
            let start = Instant::now();
            while ui.global::<Settings>().get_form_busy() {
                assert!(start.elapsed() < Duration::from_secs(8));
                std::thread::sleep(Duration::from_millis(20));
                slint::platform::update_timers_and_animations();
            }
        };

        // 1) 进入桌面编辑时全部自动解锁，取消则不修改磁盘锁态
        ctl.open_desktop(&ui, None, false).unwrap();
        let ed = ctl.desktop.borrow().as_ref().unwrap().editor.clone_strong();
        {
            let active = ctl.desktop.borrow();
            let s = active.as_ref().unwrap();
            assert!(!s.draft.card(0).locked);
            assert!(!s.draft.card(1).locked);
            assert!(!s.draft.card(dup).locked);
            assert!(!ed.get_tiles().row_data(0).unwrap().locked);
        }
        ed.invoke_finish(false);
        assert!(ctl.desktop.borrow().is_none());
        let after_cancel = AppConfig::load(&path).unwrap();
        assert!(after_cancel.widgets.card(0).locked);
        assert!(after_cancel.widgets.card(dup).locked);

        // 2) 编辑已锁组件的位置/缩放/静默态并保存：新位置生效、原锁态恢复；显式切换锁态则保留
        ctl.open_desktop(&ui, None, false).unwrap();
        let ed = ctl.desktop.borrow().as_ref().unwrap().editor.clone_strong();
        ed.invoke_place(0, 140., 90., 0., 0.);
        let moved = ctl.desktop.borrow().as_ref().unwrap().draft.clone();
        let glass = ed.get_global_glass();
        ed.invoke_action("global-glass".into(), (glass + 20) % 101);
        ed.invoke_action("global-glass".into(), (glass + 30) % 101);
        ed.invoke_action("undo".into(), 0);
        assert_eq!(ed.get_global_glass(), glass);
        assert_eq!(ctl.desktop.borrow().as_ref().unwrap().draft, moved);
        ed.invoke_resize(0, 120);
        ed.invoke_action("select".into(), 0);
        ed.invoke_action("card-ambient".into(), 1);
        assert_eq!(
            ctl.desktop.borrow().as_ref().unwrap().draft.card(0).ambient,
            Some(true)
        );
        assert!(ed.get_tiles().row_data(0).unwrap().effective_ambient);
        ed.invoke_action("card-ambient".into(), 2);
        assert_eq!(
            ctl.desktop.borrow().as_ref().unwrap().draft.card(0).ambient,
            Some(false)
        );
        assert!(!ed.get_tiles().row_data(0).unwrap().effective_ambient);
        ed.invoke_action("card-ambient".into(), 1);
        ed.invoke_action("lock".into(), 1);
        ed.invoke_action("prompt".into(), 5);
        assert!(
            !ctl.desktop
                .borrow()
                .as_ref()
                .unwrap()
                .reset_targets(5)
                .contains(&1)
        );
        ed.invoke_action("prompt".into(), 0);
        ed.invoke_action("duplicate".into(), 0);
        ed.invoke_action("undo".into(), 0);
        assert_eq!(
            ctl.desktop.borrow().as_ref().unwrap().draft.slot_count(),
            cfg.widgets.slot_count()
        );
        ed.invoke_finish(true);
        wait();
        assert!(ctl.desktop.borrow().is_none());
        let saved = AppConfig::load(&path).unwrap();
        assert!(saved.widgets.card(0).locked);
        assert!(saved.widgets.card(dup).locked);
        assert!(saved.widgets.card(1).locked);
        assert!(saved.widgets.card(0).center.is_some());
        assert_eq!(saved.widgets.clock_scale, 120);
        assert_eq!(saved.widgets.card(0).ambient, Some(true));

        // 3) 磁盘锁态在热重载前刚变化时，进入编辑应读取最新磁盘锁态；锁定后撤销应恢复原锁态
        let mut disk_latest = saved.clone();
        disk_latest.widgets.card_mut(0).locked = false;
        disk_latest.widgets.card_mut(1).locked = true;
        disk_latest.save(&path).unwrap();
        ctl.open_desktop(&ui, None, false).unwrap();
        let ed = ctl.desktop.borrow().as_ref().unwrap().editor.clone_strong();
        ed.invoke_action("lock".into(), 0);
        ed.invoke_action("lock".into(), 1);
        ed.invoke_action("undo".into(), 0);
        ed.invoke_finish(true);
        wait();
        let after_undo = AppConfig::load(&path).unwrap();
        assert!(after_undo.widgets.card(0).locked);
        assert!(after_undo.widgets.card(1).locked);

        ui.hide().unwrap();
        let _ = std::fs::remove_file(path.with_extension("widgets.lock"));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn desktop_editor_preview_handoff_cancel_commit_and_saved_mode() {
        let _win = super::super::tests::test_settings_window();
        let ui = SettingsCenter::new().unwrap();
        let mut cfg = AppConfig::default();
        cfg.widgets.enabled = true;
        cfg.widgets.clock_enabled = true;
        cfg.widgets.material = "liquid_glass".into();
        cfg.aesthetics.unified_material = "liquid_glass".into();
        let path = std::env::temp_dir().join(format!(
            "lumi-editor-p6-{}-{}.toml",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        cfg.save(&path).unwrap();
        let ctl = Controller::new(cfg.clone(), path.clone(), MessageHost::new().unwrap());
        ctl.bind_materials(&ui);
        ctl.sync_theme(&ui);
        ui.show().unwrap();
        let s = ui.global::<Settings>();
        let wait = || {
            let start = Instant::now();
            while s.get_form_busy() {
                assert!(start.elapsed() < Duration::from_secs(10));
                std::thread::sleep(Duration::from_millis(20));
                slint::platform::update_timers_and_animations();
            }
        };

        // 发起主题预览（黑曜暗夜）
        s.invoke_preview_theme(
            "obsidian_midnight".into(),
            true,
            true,
            true,
            true,
            true,
            true,
            false,
            false,
        );
        assert!(s.get_material_dirty());

        // 1) 选择“使用已应用方案”进入编辑：应保持原已应用材质，不带入预览。
        ctl.open_desktop(&ui, None, false).unwrap();
        {
            let sess = ctl.desktop.borrow();
            let sess = sess.as_ref().unwrap();
            assert_eq!(sess.draft.material, "liquid_glass");
            assert!(!sess.has_preview_theme_delta());
        }
        ctl.end_desktop(&ui, true);
        assert!(s.get_material_dirty());

        // 2) 选择“带入预览”进入编辑并取消：应保留进入前预览，磁盘不变。
        ctl.open_desktop(&ui, None, true).unwrap();
        {
            let sess = ctl.desktop.borrow();
            let sess = sess.as_ref().unwrap();
            assert_eq!(sess.draft.material, "obsidian");
            assert!(sess.has_preview_theme_delta());
        }
        let ed = ctl.desktop.borrow().as_ref().unwrap().editor.clone_strong();
        ed.invoke_finish(false);
        assert!(ctl.desktop.borrow().is_none());
        assert!(s.get_material_dirty());
        assert_eq!(
            AppConfig::load(&path).unwrap().aesthetics.unified_material,
            "liquid_glass"
        );

        // 3) 再次“带入预览”进入编辑并完成：应一次原子提交主题与布局，预览清零。
        ctl.open_desktop(&ui, None, true).unwrap();
        let ed = ctl.desktop.borrow().as_ref().unwrap().editor.clone_strong();
        ed.invoke_resize(0, 112);
        ed.invoke_finish(true);
        wait();
        assert!(ctl.desktop.borrow().is_none());
        assert!(!s.get_material_dirty());
        let saved = AppConfig::load(&path).unwrap();
        assert_eq!(saved.aesthetics.unified_material, "obsidian");
        assert_eq!(saved.widgets.material, "obsidian");
        assert_eq!(saved.widgets.clock_scale, 112);

        ui.hide().unwrap();
        let _ = std::fs::remove_file(path.with_extension("widgets.lock"));
        let _ = std::fs::remove_file(path);
    }
}
