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

#[path = "widget_layouts.rs"]
mod widget_layouts;

/// 离屏渲染外扩阴影留白（DIP），与真实桌面画布双层物理阴影空间一致，确保阴影零裁切。
const SHADOW_PAD_X: f32 = 28.0;
const SHADOW_PAD_TOP: f32 = 18.0;
const SHADOW_PAD_BOTTOM: f32 = 36.0;
const HISTORY_CAP: usize = 60;

#[derive(Default)]
struct LiveMediaState {
    media: Option<MediaSessionInfo>,
    progress: Option<MediaProgress>,
    revision: u64,
}

pub(super) struct Session {
    wallpaper_generation: u64,
    trial: Option<DesktopWidgets>,
    editor: DesktopEditor,
    _shell: Option<std::sync::mpsc::Sender<()>>,
    #[cfg(not(test))]
    _smtc: Option<lumi_island::SmtcMonitor>,
    draft: DesktopWidgets,
    history: History,
    view: Option<String>,
    displays: Vec<lumi_core::display::Monitor>,
    original: DesktopWidgets,
    saved_locks: Vec<bool>,
    lock_overridden: Vec<bool>,
    persona_name: String,
    original_extras: widget_edit::WidgetExtras,
    draft_extras: widget_edit::WidgetExtras,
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
    Some((
        to_u64(idle),
        to_u64(kernel).saturating_add(to_u64(user)),
    ))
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
    let path = AppConfig::data_dir().join("cache").join("weather.json");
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

fn is_local_daytime() -> bool {
    let now = unsafe { GetLocalTime() };
    (7..19).contains(&now.wHour)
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
        if self.draft_extras.auto_day_night_theme {
            is_local_daytime()
        } else {
            theme::is_apps_light_theme()
        }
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

    fn monitor_size_dip(&self) -> [f32; 2] {
        let dip_factor = 96.0 / self.dpi.max(1) as f32;
        if self.full.right > self.full.left {
            [
                ((self.full.right - self.full.left) as f32 * dip_factor).max(1.0),
                ((self.full.bottom - self.full.top) as f32 * dip_factor).max(1.0),
            ]
        } else {
            [self.screen[0].max(1.0), self.screen[1].max(1.0)]
        }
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
        let topology_changed = !next
            .iter()
            .map(|m| (&m.name, m.work, m.dpi, m.primary))
            .eq(self
                .displays
                .iter()
                .map(|m| (&m.name, m.work, m.dpi, m.primary)));
        self.displays = next;
        let displays = &self.displays;
        let secondary = self.draft.monitor == "secondary";
        let Some(m) = self
            .view
            .as_ref()
            .and_then(|name| displays.iter().find(|m| m.matches_name(name)))
            .or_else(|| displays.iter().find(|m| m.primary != secondary))
            .or_else(|| displays.iter().find(|m| m.primary))
        else {
            return false;
        };
        if !topology_changed && self.work == m.work && self.full == m.area && self.dpi == m.dpi {
            return false;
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
        if self.view.is_none() && secondary && m.primary {
            self.notify("未检测到副屏，暂时在主屏编辑。")
        }
        true
    }

    fn sync_bounds(&mut self) -> bool {
        let moved = self.monitor();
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
        let cfg = &self.draft;
        let enabled = cfg.slots();
        self.layout_model();
        let mut blocks = self.blocks.clone();
        if !self.editor.get_clean() {
            reserve_controls(&mut blocks, self.screen);
        }
        let mut visible = enabled;
        if !self.displays.is_empty() {
            for (i, on) in visible.iter_mut().enumerate() {
                *on &= cfg
                    .card_monitor_index(i, &self.displays)
                    .is_some_and(|k| self.displays[k].work == self.work);
            }
        }
        self.positions = layout::layout_slots(cfg, self.screen, &blocks, visible);
        // 编辑控制坞只为自动布局预留空间，手动定位在编辑与纯净预览中保持一致。
        if !self.editor.get_clean() && (0..cfg.slot_count()).any(|k| cfg.card(k).center.is_some()) {
            let manual: [bool; layout::CAPACITY] =
                std::array::from_fn(|i| visible[i] && cfg.card(i).center.is_some());
            let actual = layout::layout_slots(cfg, self.screen, &self.blocks, manual);
            for (i, &placed) in manual.iter().enumerate() {
                if placed {
                    self.positions[i] = actual[i];
                }
            }
        }
        let dip_factor = 96.0 / self.dpi.max(1) as f32;
        let monitor_size = self.monitor_size_dip();
        let work_offset = if self.full.right > self.full.left {
            [
                (self.work.left - self.full.left) as f32 * dip_factor,
                (self.work.top - self.full.top) as f32 * dip_factor,
            ]
        } else {
            [0.0, 0.0]
        };
        let render_dpi = self.dpi.clamp(96, 192);
        let dpi_scale = render_dpi as f32 / 96.0;
        let desktop_light = self.desktop_light();
        let live_wallpaper = lumi_render::wallpaper::has_live_wallpaper();
        let (media_snapshot, progress_snapshot) = self
            .media_shared
            .lock()
            .ok()
            .map(|m| (m.media.clone(), m.progress))
            .unwrap_or((None, None));
        // 预览沿用隔离样例，避免把真实歌名与示例歌词拼在一起。
        let sample = enabled.iter().enumerate().any(|(i, &on)| on && cfg.kind(i) == layout::LYRICS_WIDGET_INDEX)
            .then(crate::lyrics_canvas::build_demo_lyrics);
        let sample_media = sample.as_ref().map(|l| lumi_core::event::MediaSessionInfo {
            title: l.title.clone(), artist: "歌词预览".into(), album: String::new(),
            lyric: None, is_playing: false, is_video: false, can_seek: false,
            accent_rgb: Some([125, 185, 245]), artwork: None, source_app: String::new(),
            song_id: None, volume: None,
        });
        let companion_preview = widgets::CompanionWidgetInfo {
            persona: self.persona_name.clone(),
            status: "随时在呢".into(),
            message: "随时都在，想聊什么都可以找我。".into(),
            hint: "在灵动岛或设置中心随时继续对话".into(),
        };
        let old = self.editor.get_tiles();
        let mut render_failed = false;
        let mut tiles = Vec::with_capacity(cfg.slot_count());

        for (i, a) in self
            .positions
            .iter()
            .take(cfg.slot_count())
            .copied()
            .enumerate()
        {
            let kind = cfg.kind(i);
            let [fw, fh] = cfg.base_size(i);
            let card_scale = (a.w / fw.max(1.0)).max(0.1);
            let mut item = tile(a);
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
                            media: if lyric_card { sample_media.as_ref() } else { media_snapshot.as_ref() },
                            media_progress: if lyric_card { Some(lumi_core::event::MediaProgress {
                                position_seconds: 5.8, duration_seconds: 18.0, sampled_at: Instant::now(),
                            }) } else { progress_snapshot },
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
                                        let rect = widgets::cards::lyrics::content_rect(size, cfg.effective_style_variant(i), cfg.lyrics_widget_show_controls);
                                        let input = lumi_lyrics::LyricsFrameInput {
                                            width: rect.right - rect.left, height: rect.bottom - rect.top,
                                            style: &cfg.lyrics_widget_style, render_mode: "yrc", align: "center",
                                            font_size: match size {
                                                layout::WidgetSizeClass::Small => 14.0,
                                                layout::WidgetSizeClass::Banner => 15.0,
                                                _ => 21.0,
                                            },
                                            opacity: 1.0, show_translation: true,
                                            light_mode: cfg.resolved_theme_mode(i).unwrap_or(desktop_light),
                                            accent_rgb: sample_media.as_ref().and_then(|m| m.accent_rgb),
                                            lit_color_rgb: None, dim_color_rgb: None, artwork: None, lyrics: Some(lines),
                                            pos_secs: 5.8, duration_secs: Some(18.0), is_playing: false, dt_secs: 0.033,
                                            elapsed_secs: 5.8, hover_point: None,
                                        };
                                        c.with_clip(rect, || c.with_translation(rect.left, rect.top, || {
                                            lumi_lyrics::LyricsEngine::new().draw(c, &input).map(|_| ())
                                        }))?;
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

        let ui = &self.editor;
        ui.set_can_undo(self.history.can_undo());
        ui.set_can_redo(self.history.can_redo());
        ui.set_screens(widget_edit::screen_labels(&self.displays));
        ui.set_view_screen(
            self.displays
                .iter()
                .position(|m| m.work == self.work)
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
        ui.set_global_material(widget_edit::canonical_material_index(&cfg.material));
        ui.set_global_theme_mode(widget_edit::theme_mode_index(Some(&cfg.theme_mode)));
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
            !self.draft_extras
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
            ui.set_card_theme_mode(widget_edit::theme_mode_index(selected.theme_mode.as_deref()));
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

    fn action(&mut self, action: &str, n: i32) {
        if self.editor.get_busy() {
            return;
        }
        let i = self.editor.get_selected() as usize;
        let j = n as usize;
        if self.trial.is_some() && !matches!(action, "apply-plan" | "discard-plan") {
            return;
        }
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
                self.history
                    .step_with_locks(cfg, &mut self.lock_overridden, action == "redo");
                self.editor
                    .set_event_name(cfg.countdown_title.as_str().into());
                self.editor
                    .set_event_date(cfg.countdown_target_date.as_str().into());
                if i >= cfg.slot_count() && self.editor.get_selected() >= 0 {
                    self.editor.set_selected(-1);
                }
                if let Some(k) = (0..layout::COUNT).find(|&k| old.card(k) != cfg.card(k)) {
                    self.view = cfg.card(k).monitor.clone();
                }
                self.sync_bounds();
                self.refresh(None);
                return;
            }
            "view" if j <= self.displays.len() => {
                self.view = j.checked_sub(1).map(|k| self.displays[k].name.clone());
                self.sync_bounds();
                redraw = None;
            }
            "screen" if i < cfg.slot_count() && !cfg.card(i).locked && j <= self.displays.len() => {
                cfg.card_mut(i).monitor = j.checked_sub(1).map(|k| self.displays[k].name.clone());
                self.view = cfg.card(i).monitor.clone();
                self.sync_bounds();
                redraw = None;
            }
            "preview" => {}
            "select" if (-3..cfg.slot_count() as i32).contains(&n) => self.editor.set_selected(n),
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
                    "mica" => "metal",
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
                cfg.theme_mode = widget_edit::theme_mode_key(n).unwrap_or_default().to_owned();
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
                self.refresh(None);
                return;
            }
            "day-night" => {
                self.draft_extras.auto_day_night_theme = n != 0;
                self.refresh(None);
                return;
            }
            "weather-loc" => {
                self.draft_extras.weather_location_mode =
                    if n == 0 { "auto_ip" } else { "manual" }.into();
                self.refresh_where(|_, _| false);
                return;
            }
            "weather-temp" => {
                self.draft_extras.weather_temp_unit =
                    if n == 1 { "fahrenheit" } else { "celsius" }.into();
                self.refresh_where(|_, _| false);
                return;
            }
            "weather-wind" => {
                self.draft_extras.weather_wind_unit = if n == 1 { "ms" } else { "kmh" }.into();
                self.refresh_where(|_, _| false);
                return;
            }
            "weather-interval" => {
                self.draft_extras.weather_refresh_interval_mins =
                    widget_edit::weather_interval_value(j);
                self.refresh_where(|_, _| false);
                return;
            }
            "weather-aqi" => {
                self.draft_extras.weather_enable_aqi = n != 0;
                self.refresh_where(|_, _| false);
                return;
            }
            "dev-low" => {
                self.draft_extras.devices_low_battery_threshold = n.clamp(10, 50) as u32;
                self.refresh_where(|_, _| false);
                return;
            }
            "dev-poll" => {
                self.draft_extras.devices_poll_interval_secs = widget_edit::devices_poll_value(j);
                self.refresh_where(|_, _| false);
                return;
            }
            "dev-offline" => {
                self.draft_extras.devices_show_offline = n != 0;
                self.refresh_where(|_, _| false);
                return;
            }
            "dev-earbuds" => {
                self.draft_extras.devices_show_earbuds_detail = n != 0;
                self.refresh_where(|_, _| false);
                return;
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
                cfg.set_slot(j, !cfg.slots()[j]);
                if cfg.slots()[j]
                    && let Some(m) = cfg.card_monitor_index(j, &self.displays)
                {
                    self.view = Some(self.displays[m].name.clone());
                    self.sync_bounds();
                }
                if i == j {
                    self.editor.set_selected(-1)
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
                for k in 0..cfg.slot_count() {
                    reset_position(cfg, k);
                    cfg.card_mut(k).scale = 100;
                }
                cfg.clock_scale = 100;
                self.view = None;
                self.sync_bounds();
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
        self.history
            .record_with_locks(old, old_locks, &self.draft, &self.lock_overridden, action, i);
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

impl Controller {
    pub(super) fn bind_desktop(self: &Rc<Self>, ui: &SettingsCenter) {
        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        ui.global::<Settings>().on_edit_desktop(move || {
            let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) else {
                return;
            };
            if ctl.desktop.borrow().is_some() || ui.global::<Settings>().get_form_busy() {
                return;
            }
            if ctl.desktop_start.running() {
                return;
            }
            ctl.ipc.preview(PREVIEW_END);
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
                    )
                        && shell.MinimizeAll().is_ok() {
                            let _ = ready.send(());
                            let _ = wait.recv();
                            let _ = shell.UndoMinimizeALL();
                        }
                    CoUninitialize();
                }
            });
            let mut release = Some(release);
            let owner = Rc::downgrade(&ctl);
            let main = ui.as_weak();
            let start = Instant::now();
            ctl.desktop_start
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
                    if let Err(e) = ctl.open_desktop(&ui, release.take().filter(|_| ok)) {
                        ctl.status(&ui, &format!("无法启动桌面编辑器：{e}"));
                    } else if !ok && let Some(session) = ctl.desktop.borrow().as_ref() {
                        session.notify("无法自动显示桌面，请手动收起遮挡窗口。");
                    }
                });
        });
    }

    fn open_desktop(
        self: &Rc<Self>,
        ui: &SettingsCenter,
        shell: Option<std::sync::mpsc::Sender<()>>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        // 进入编辑前先同步磁盘最新状态（如刚在日常桌面锁定/解锁组件但热重载尚未防抖触发）
        if self.state.borrow().file.pending_count() == 0
            && let Ok(disk) = AppConfig::load(&self.path)
        {
            self.state.borrow_mut().file.accept_external(disk);
        }
        let (mut draft, persona_name, extras, devices) = {
            let state = self.state.borrow();
            let cfg = &state.file.config;
            let persona_name = cfg
                .personas()
                .current()
                .map_or_else(|| "微光".into(), |p| p.name.clone());
            (
                cfg.widgets.clone(),
                persona_name,
                widget_edit::WidgetExtras::from_config(cfg),
                state.wireless_devices.clone(),
            )
        };
        let ed = DesktopEditor::new()?;
        let original = draft.clone();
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
            history.record_with_locks(
                prior,
                lock_overridden.clone(),
                &draft,
                &lock_overridden,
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
            displays: vec![],
            draft,
            persona_name,
            original_extras: extras.clone(),
            draft_extras: extras,
            editor: ed.clone_strong(),
            surface: OffscreenSurface::new(init_surface_size[0], init_surface_size[1])?,
            surface_size: init_surface_size,
            screen: [1.; 2],
            work: RECT::default(),
            full: RECT::default(),
            dpi: 0,
            positions: Default::default(),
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
        ed.on_action(move |action, n| {
            if let Some(ctl) = ctl.upgrade()
                && let Some(s) = ctl.desktop.borrow_mut().as_mut()
            {
                s.action(&action, n);
            }
        });
        let ctl = Rc::downgrade(self);
        ed.on_place(move |n, x, y| {
            if let Some(ctl) = ctl.upgrade()
                && let Some(s) = ctl.desktop.borrow_mut().as_mut()
                && let Some(a) = s.positions.get(n as usize).copied()
            {
                let i = n as usize;
                if s.trial.is_some() || s.editor.get_busy() || a.w <= 0. || s.draft.card(i).locked {
                    return;
                }
                let old = s.draft.clone();
                let old_locks = s.lock_overridden.clone();
                // 指针捕获允许拖出编辑窗口。用源屏 DPI 换算物理坐标，再映射到目标工作区。
                let px = s.work.left as f32 + (x + a.w / 2.) * s.dpi as f32 / 96.;
                let py = s.work.top as f32 + (y + a.h / 2.) * s.dpi as f32 / 96.;
                if let Some(target) = s.displays.iter().find(|m| {
                    m.work != s.work
                        && (m.area.left..m.area.right).contains(&(px as i32))
                        && (m.area.top..m.area.bottom).contains(&(py as i32))
                }) {
                    let r = target.work;
                    s.view = Some(target.name.clone());
                    s.draft.card_mut(i).monitor = s.view.clone();
                    s.draft.card_mut(i).center = Some([
                        ((px - r.left as f32) * 10000. / (r.right - r.left).max(1) as f32)
                            .round()
                            .clamp(0., 10000.) as i32,
                        ((py - r.top as f32) * 10000. / (r.bottom - r.top).max(1) as f32)
                            .round()
                            .clamp(0., 10000.) as i32,
                    ]);
                    s.history
                        .record_with_locks(old, old_locks, &s.draft, &s.lock_overridden, "place", i);
                    s.sync_bounds();
                    s.refresh(None);
                    return;
                }
                let peers: Vec<Area> = s
                    .positions
                    .iter()
                    .enumerate()
                    .filter(|(k, r)| *k != i && r.w > 0.0 && r.h > 0.0)
                    .map(|(_, r)| *r)
                    .collect();
                let snapped = layout::snap_area(
                    Area { x, y, ..a },
                    s.screen,
                    &peers,
                    if unsafe {
                        windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(0x12)
                    } < 0
                    {
                        0.
                    } else {
                        layout::SNAP_THRESHOLD
                    },
                );
                s.draft.card_mut(i).center = Some(snapped.center(s.screen));
                s.history
                    .record_with_locks(old, old_locks, &s.draft, &s.lock_overridden, "place", i);
                s.refresh(Some(i));
            }
        });
        let ctl = Rc::downgrade(self);
        ed.on_resize(move |n, size| {
            if let Some(ctl) = ctl.upgrade()
                && let Some(s) = ctl.desktop.borrow_mut().as_mut()
                && (n as usize) < s.draft.slot_count()
            {
                if s.trial.is_some() || s.editor.get_busy() || s.draft.card(n as usize).locked {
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
                s.history.record_with_locks(
                    old,
                    old_locks,
                    &s.draft,
                    &s.lock_overridden,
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
                s.editor.set_busy(true);
                Change::DesktopEdit {
                    widgets: Box::new(merged),
                    extras,
                }
            };
            ctl.submit_form(&ui, change, super::forms::Form::Desktop);
        });
        let weak = ed.as_weak();
        ed.window().on_close_requested(move || {
            if let Some(ed) = weak.upgrade() {
                ed.invoke_finish(false)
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

                // 静态壁纸预烘焙完成时立即重绘全部卡片，保证玻璃/云母折射与真实桌面一致。
                if !lumi_render::wallpaper::has_live_wallpaper() {
                    let current = lumi_render::wallpaper::contrast_generation(s.monitor_size_dip());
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
                s.editor.set_busy(false);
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
            ctl.open_desktop(&ui, None).unwrap();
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
            ed.invoke_place(0, 120., 80.);
            ed.invoke_resize(0, 180);
            ed.invoke_action("lock".into(), 0);
            let card = ctl.desktop.borrow().as_ref().unwrap().draft.card(0).clone();
            ed.invoke_place(0, 420., 320.);
            ed.invoke_resize(0, 60);
            let active = ctl.desktop.borrow();
            let draft = &active.as_ref().unwrap().draft;
            assert_eq!(draft.card(0), &card);
            assert_eq!(draft.clock_scale, 180);
            assert_eq!(draft.card(0).size_class, Some(layout::WidgetSizeClass::Wide));
            assert_eq!(draft.card(0).style_variant.as_deref(), Some("swiss_analog"));
            assert_eq!(draft.card(0).glass_intensity, Some(80));
            assert_eq!(draft.card(0).theme_mode.as_deref(), Some("dark"));
            assert_eq!(draft.theme_mode, "light");
            assert_eq!(active.as_ref().unwrap().draft_extras.glass_blur_strength, 48);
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
        ed.invoke_place(7, 240., 140.);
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
    fn desktop_editor_renders_real_cards() {
        let win = super::super::tests::test_settings_window();
        let ed = DesktopEditor::new().unwrap();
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
            wallpaper_generation: 0,
            trial: None,
            _shell: None,
            original: draft.clone(),
            saved_locks: vec![],
            lock_overridden: vec![],
            history: History::default(),
            view: None,
            displays: vec![],
            draft,
            persona_name: "微光".into(),
            original_extras: widget_edit::WidgetExtras::from_config(&AppConfig::default()),
            draft_extras: widget_edit::WidgetExtras::from_config(&AppConfig::default()),
            editor: ed.clone_strong(),
            surface: OffscreenSurface::new(640, 460).unwrap(),
            surface_size: [640, 460],
            screen: [1260., 760.],
            work: RECT::default(),
            full: RECT::default(),
            dpi: 96,
            positions: Default::default(),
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
            "acrylic",
            "mica",
            "metal",
            "paper",
            "obsidian",
            "borderless",
            "liquid_glass",
        ] {
            s.action("cycle", 2);
            assert_eq!(s.draft.card(2).material, expected);
        }
        s.action("global", 9);
        assert_eq!(s.draft.card(2).material, "liquid_glass");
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
        // 模拟负坐标副屏。编辑器只显示当前屏幕，在断开和重连时不改变单项绑定。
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
        ctl.open_desktop(&ui, None).unwrap();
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
        ctl.open_desktop(&ui, None).unwrap();
        let ed = ctl.desktop.borrow().as_ref().unwrap().editor.clone_strong();
        ed.invoke_place(0, 140., 90.);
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
        ctl.open_desktop(&ui, None).unwrap();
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
}
