mod clock;
pub(crate) use clock::LyricClock;
mod editor;
pub mod placement;
mod screens;

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use lumi_core::{
    config::{AppConfig, DesktopLyrics, Visualizer},
    display::to_pixels,
    event::{LumiEvent, MediaControlCommand, MediaProgress},
    lyrics::SharedLyrics,
};
use lumi_lyrics::{LyricLineHit, LyricsEngine, LyricsFrameInput, draw_drag_frame};
use lumi_render::{
    device::Device,
    window::{
        OVERLAY_CAPTURE_LOST, OVERLAY_DPI_CHANGED, OVERLAY_MOUSE_CLICK, OVERLAY_MOUSE_LEAVE,
        OVERLAY_MOUSE_MOVE, OVERLAY_MOUSE_PRESS, OverlayCursor, OverlayWindow, overlay_point,
    },
};
use lumi_visualizer::{attach_to_desktop, set_desktop_bounds};
use windows::Win32::{
    Foundation::{LPARAM, POINT, RECT, WPARAM},
    System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
    UI::{
        Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE, VK_MENU},
        WindowsAndMessaging::{
            GetCursorPos, HWND_NOTOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER,
            SWP_NOSIZE, SetWindowPos,
        },
    },
};

use crate::runtime::{FeatureModule, ModuleAction, RuntimeContext};
use editor::Editor;
use placement::{LyricsDrag, LyricsPlacement, ResizeEdge, rect_size};

const DODGE_BUFFER_DIP: f32 = 12.0;
const DODGE_MIN_OPACITY: f32 = 0.06;
const QUIET_FADE_MS: u128 = 900;
const BATTERY_FRAME_INTERVAL: Duration = Duration::from_millis(33);
const NORMAL_FRAME_INTERVAL: Duration = Duration::from_millis(16);

pub struct DesktopLyricsModule {
    config: DesktopLyrics,
    visualizer: Visualizer,
    exclude_from_capture: bool,
    window: Option<OverlayWindow>,
    device: Option<Device>,
    placement: Option<LyricsPlacement>,
    engine: LyricsEngine,
    editor: Editor,
    drag: Option<LyricsDrag>,
    hits: Vec<LyricLineHit>,
    lyrics: Option<Arc<SharedLyrics>>,
    clock: LyricClock,
    source_allowed: bool,
    accent_rgb: Option<[u8; 3]>,
    artwork: Option<Arc<lumi_core::event::ArtworkBitmap>>,
    wallpaper_light: Option<bool>,
    fullscreen: bool,
    screens: screens::Screens,
    last_line: Option<usize>,
    last_hold: Option<usize>,
    alt_temp_unlocked: bool,
    hover_point: Option<[f32; 2]>,
    dodge_opacity: f32,
    quiet_since: Option<Instant>,
    last_frame_at: Option<Instant>,
    started_at: Instant,
    last_power_check: Option<Instant>,
    on_battery: bool,
    dirty: bool,
    last_passthrough: Option<bool>,
    last_layer_floating: Option<bool>,
    window_failed: bool,
}

impl Default for DesktopLyricsModule {
    fn default() -> Self {
        Self {
            config: DesktopLyrics::default(),
            visualizer: Visualizer::default(),
            exclude_from_capture: false,
            window: None,
            device: None,
            placement: None,
            engine: LyricsEngine::new(),
            editor: Editor::default(),
            drag: None,
            hits: Vec::new(),
            lyrics: None,
            clock: LyricClock::default(),
            source_allowed: true,
            accent_rgb: None,
            artwork: None,
            wallpaper_light: None,
            fullscreen: false,
            screens: Default::default(),
            last_line: None,
            last_hold: None,
            alt_temp_unlocked: false,
            hover_point: None,
            dodge_opacity: 1.0,
            quiet_since: None,
            last_frame_at: None,
            started_at: Instant::now(),
            last_power_check: None,
            on_battery: false,
            dirty: false,
            last_passthrough: None,
            last_layer_floating: None,
            window_failed: false,
        }
    }
}

impl DesktopLyricsModule {
    fn should_be_awake(&self, now: Instant) -> bool {
        let has_playing_lyrics = self.clock.is_playing && self.source_allowed && self.lyrics.is_some();
        let fading_out = self
            .quiet_since
            .is_some_and(|since| now.duration_since(since).as_millis() < QUIET_FADE_MS);
        has_playing_lyrics
            || fading_out
            || self.config.can_edit_layout()
            || self.editing()
            || self.alt_temp_unlocked
    }

    /// 智能休眠：释放窗口与工具栏，保留配置与播放进度，下次放歌原位自动唤醒。
    fn sleep_window(&mut self) {
        if self.window.is_some() || self.editor.visible() || self.drag.is_some() {
            self.release_window();
        } else {
            self.dirty = false;
        }
    }

    fn release_window(&mut self) {
        self.editor.hide();
        self.drag = None;
        self.hits.clear();
        self.window = None;
        self.screens = Default::default();
        self.device = None;
        self.engine = LyricsEngine::new();
        self.last_line = None;
        self.last_hold = None;
        self.placement = None;
        self.last_passthrough = None;
        self.last_layer_floating = None;
        self.alt_temp_unlocked = false;
        self.hover_point = None;
        self.dodge_opacity = 1.0;
        self.dirty = false;
    }

    fn effective_light(&self) -> bool {
        match self.config.theme_mode.as_str() {
            "light" => true,
            "dark" => false,
            _ => self.wallpaper_light.unwrap_or(false),
        }
    }

    fn effective_pos_secs(&self, now: Instant) -> f32 {
        self.clock.display_with_lyrics(self.lyrics.as_deref(), now, self.config.offset_ms)
    }

    fn editing(&self) -> bool {
        self.editor.open || self.drag.is_some()
    }

    /// 根据当前悬停或拖拽边缘返回对应鼠标游标。
    fn cursor_for_point(&self, local: POINT, can_drag: bool, scale: f32) -> OverlayCursor {
        if let Some(drag) = &self.drag {
            return cursor_for_edges(drag.horizontal, drag.vertical);
        }
        if can_drag
            && let Some(p) = &self.placement
        {
            let (w, h) = rect_size(p.bounds);
            let grip = to_pixels(10.0, p.dpi).max(1);
            let eh = ResizeEdge::at(local.x, w.max(1), grip);
            let ev = ResizeEdge::at(local.y, h.max(1), grip);
            return cursor_for_edges(eh, ev);
        }
        let lx = local.x as f32 * scale;
        let ly = local.y as f32 * scale;
        if self.hits.iter().any(|h| h.contains(lx, ly)) {
            OverlayCursor::Hand
        } else {
            OverlayCursor::Arrow
        }
    }

    fn auto_calibrate_from_hint(&mut self, now: Instant, force: bool) -> bool {
        let changed = self.clock.calibrate(self.lyrics.as_deref(), now, force);
        self.dirty |= changed;
        changed
    }

    fn matches_hwnd(&self, wparam: WPARAM) -> bool {
        self.window
            .as_ref()
            .is_some_and(|w| w.hwnd().0 as usize == wparam.0)
    }

    fn refresh_power_status(&mut self, now: Instant) {
        if self
            .last_power_check
            .is_some_and(|last| now.duration_since(last) < Duration::from_secs(5))
        {
            return;
        }
        self.last_power_check = Some(now);
        let mut status = SYSTEM_POWER_STATUS::default();
        if unsafe { GetSystemPowerStatus(&mut status) }.is_ok() {
            self.on_battery = status.ACLineStatus == 0;
        }
    }

    fn sync_window_mode(&mut self, host: windows::Win32::Foundation::HWND) {
        if self.window_failed || self.drag.is_some() {
            return;
        }
        if self.placement.is_none() {
            let Some(next_placement) = LyricsPlacement::for_monitor(
                &self.screens.all,
                &self.config,
                &self.visualizer,
            ) else {
                return;
            };
            if let Some(window) = &self.window {
                let _ = set_desktop_bounds(window.hwnd(), next_placement.bounds, false);
                self.dirty = true;
            }
            self.placement = Some(next_placement);
        }
        let Some(bounds) = self.placement.as_ref().map(|p| p.bounds) else {
            return;
        };

        if self.window.is_none() {
            self.engine.trigger_fade_in();
            match OverlayWindow::new_interactive(host, bounds) {
                Ok(window) => {
                    if self.exclude_from_capture {
                        let _ = window.capture_excluded(true);
                    }
                    self.window = Some(window);
                    self.dirty = true;
                }
                Err(error) => {
                    eprintln!("Unable to create desktop lyrics window: {error}");
                    self.window_failed = true;
                    return;
                }
            }
        }

        let floating = self.config.is_floating_layer();
        let passthrough = self.config.click_through && !self.alt_temp_unlocked;
        if let Some(window) = &self.window {
            if self.last_layer_floating != Some(floating) {
                if floating {
                    let _ = window.set_topmost(true);
                } else {
                    // 先退出 Win32 TOPMOST 带，避免从 floating 切回 background 后残留 WS_EX_TOPMOST。
                    let _ = unsafe {
                        SetWindowPos(
                            window.hwnd(),
                            HWND_NOTOPMOST,
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                        )
                    };
                    let _ = attach_to_desktop(window.hwnd(), self.config.can_edit_layout());
                }
                self.last_layer_floating = Some(floating);
                self.dirty = true;
            }
            if self.last_passthrough != Some(passthrough) {
                let _ = window.set_mouse_passthrough(passthrough);
                self.last_passthrough = Some(passthrough);
            }
        }
    }

    fn apply_config_update(
        &mut self,
        next: DesktopLyrics,
        preserve_placement: bool,
        ctx: &RuntimeContext<'_>,
    ) {
        if self.config != next {
            let layout_changed = self.config.style != next.style
                || self.config.layer != next.layer
                || self.config.anchor != next.anchor
                || self.config.width_mode != next.width_mode
                || self.config.position != next.position
                || self.config.size != next.size;
            let layer_changed = self.config.layer != next.layer;
            if layout_changed || self.config.display != next.display {
                self.screens.mirrors.clear();
            }
            self.config = next.clone();
            if layout_changed && !preserve_placement && self.drag.is_none() {
                self.placement = None;
            }
            if layer_changed {
                self.last_layer_floating = None;
            }
            self.dirty = true;
            ctx.emit(LumiEvent::DesktopLyricsUpdated(Box::new(next)));
        }
    }
}

impl FeatureModule for DesktopLyricsModule {
    fn id(&self) -> &'static str {
        "desktop_lyrics"
    }

    fn on_config(
        &mut self,
        config: &AppConfig,
        previous: Option<&AppConfig>,
        _ctx: &mut RuntimeContext<'_>,
    ) {
        let prev_enabled = self.config.enabled;
        let style_or_layout_changed = self.config.display != config.lyrics.display
            || self.config.mirror != config.lyrics.mirror
            || self.config.style != config.lyrics.style
            || self.config.layer != config.lyrics.layer
            || self.config.anchor != config.lyrics.anchor
            || self.config.width_mode != config.lyrics.width_mode
            || self.config.position != config.lyrics.position
            || self.config.size != config.lyrics.size
            || self.visualizer.enabled != config.visualizer.enabled
            || self.visualizer.height_px != config.visualizer.height_px;
        let capture_changed = self.exclude_from_capture != config.general.exclude_from_capture;

        if style_or_layout_changed || capture_changed {
            self.screens.mirrors.clear();
        }
        self.config = config.lyrics.clone();
        self.visualizer = config.visualizer.clone();
        self.exclude_from_capture = config.general.exclude_from_capture;
        self.window_failed = false;

        if !self.config.enabled {
            if prev_enabled || self.window.is_some() {
                self.release_window();
            }
            return;
        }
        if capture_changed && let Some(window) = &self.window {
            let _ = window.capture_excluded(self.exclude_from_capture);
        }
        if !prev_enabled && self.clock.is_playing {
            self.quiet_since = None;
        }
        if previous.is_none() || !prev_enabled || style_or_layout_changed {
            self.last_layer_floating = None;
            if self.drag.is_none() {
                self.placement = None;
            }
        }
        self.dirty = true;
    }

    fn on_event(&mut self, event: &LumiEvent, _ctx: &mut RuntimeContext<'_>) {
        let enabled = self.config.enabled;
        match event {
            LumiEvent::MediaUpdated(media) => {
                let now = Instant::now();
                if let Some(info) = media {
                    let allowed = Visualizer::source_matches_app(
                        &self.visualizer.source,
                        &info.source_app,
                    );
                    self.source_allowed = allowed;
                    if allowed {
                        let was_playing = self.clock.is_playing;
                        if self.clock.media(info, now) {
                            self.hits.clear();
                            self.lyrics = None;
                        }
                        self.accent_rgb = info.accent_rgb;
                        self.artwork = info.artwork.clone();
                        if info.is_playing {
                            self.quiet_since = None;
                        } else if was_playing && enabled {
                            self.quiet_since = Some(now);
                        }
                        if enabled && self.clock.progress.is_none() {
                            self.auto_calibrate_from_hint(now, false);
                        }
                    } else {
                        self.clock = LyricClock::default();
                        if enabled {
                            self.quiet_since = Some(now);
                        }
                    }
                } else {
                    self.clock = LyricClock::default();
                    self.accent_rgb = None;
                    self.artwork = None;
                    if enabled {
                        self.quiet_since = Some(now);
                    }
                }
                if enabled {
                    self.dirty = true;
                }
            }
            LumiEvent::MediaControl(MediaControlCommand::Seek(seconds)) => {
                self.clock.seek(*seconds, Instant::now());
                self.dirty |= enabled;
            }
            LumiEvent::MediaProgressUpdated(progress) => {
                self.clock.sample(*progress);
                // 播放中由帧调度检测换行、停顿和扫色，采样本身不强制重绘。
                if enabled && !self.clock.is_playing {
                    self.dirty = true;
                }
            }
            LumiEvent::LyricsUpdated(shared) => {
                self.lyrics = shared.clone();
                if self.lyrics.is_some() && self.clock.is_playing {
                    self.quiet_since = None;
                }
                if enabled {
                    if self.lyrics.is_some() && self.clock.progress.is_none() {
                        self.auto_calibrate_from_hint(Instant::now(), false);
                    }
                    self.dirty = true;
                }
            }
            LumiEvent::FullscreenStateChanged(_) => {
                self.screens.foreground_at = None;
                self.dirty |= enabled;
            }
            LumiEvent::WallpaperThemeChanged(light) => {
                self.wallpaper_light = *light;
                if enabled {
                    self.dirty = true;
                }
            }
            _ => {}
        }
    }

    fn on_action(&mut self, action: &ModuleAction, _ctx: &mut RuntimeContext<'_>) -> bool {
        if let ModuleAction::Command { target, name } = action
            && *target == "desktop_lyrics"
            && name == "reattach"
        {
            self.last_layer_floating = None;
            self.screens.checked = None;
            self.dirty = true;
            return true;
        }
        false
    }

    fn on_window_message(
        &mut self,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        ctx: &mut RuntimeContext<'_>,
    ) -> bool {
        if !self.config.enabled || !self.matches_hwnd(wparam) {
            return false;
        }
        let local = overlay_point(lparam);
        let dpi = self.placement.as_ref().map_or(96, |p| p.dpi.max(1));
        let scale = 96.0 / dpi as f32;
        let can_drag = self.config.can_edit_layout() || self.alt_temp_unlocked;

        match message {
            OVERLAY_DPI_CHANGED => {
                // 跨屏拖动会同步收到 DPI 消息，松手后再按新工作区确认位置。
                self.screens.checked = None;
                if self.drag.is_none() {
                    self.placement = None;
                }
                self.dirty = true;
            }
            OVERLAY_MOUSE_LEAVE => {
                self.hover_point = None;
                if let Some(window) = &self.window {
                    window.set_cursor(OverlayCursor::Arrow);
                }
                self.dirty = true;
            }
            OVERLAY_MOUSE_MOVE => {
                let cursor = self.cursor_for_point(local, can_drag, scale);
                if let Some(window) = &self.window {
                    window.set_cursor(cursor);
                }
                let pt = [local.x as f32 * scale, local.y as f32 * scale];
                if self.hover_point != Some(pt) {
                    self.hover_point = Some(pt);
                    if self.config.style == "fluid" || self.config.style == "cinema" {
                        self.dirty = true;
                    }
                }
                if let Some(drag) = &mut self.drag {
                    if unsafe { GetAsyncKeyState(VK_ESCAPE.0 as i32) } < 0 {
                        let start = drag.start_placement.clone();
                        self.drag = None;
                        if let Some(window) = &self.window {
                            let _ = set_desktop_bounds(window.hwnd(), start.bounds, false);
                        }
                        self.placement = Some(start);
                        self.dirty = true;
                        return true;
                    }
                    let mut cursor = POINT::default();
                    if unsafe { GetCursorPos(&mut cursor) }.is_ok()
                        && let Some((next_p, bounds)) =
                            drag.compute_at_cursor(&self.screens.all, cursor)
                        && let Some(window) = &self.window
                    {
                        let before_size = self.placement.as_ref().map(|p| placement::rect_size(p.bounds));
                        let before_dpi = self.placement.as_ref().map(|p| p.dpi);
                        let _ = set_desktop_bounds(window.hwnd(), bounds, false);
                        let mut updated = next_p;
                        updated.bounds = bounds;
                        let resized = before_size != Some(placement::rect_size(bounds))
                            || before_dpi != Some(updated.dpi);
                        self.placement = Some(updated);
                        if resized {
                            self.dirty = true;
                        }
                    }
                }
            }
            OVERLAY_MOUSE_PRESS => {
                if can_drag && let Some(p) = &self.placement {
                    self.drag = Some(LyricsDrag::begin(p, local));
                    self.dirty = true;
                }
            }
            OVERLAY_MOUSE_CLICK => {
                let finished_drag = self.drag.take();
                if let Some(drag) = finished_drag
                    && drag.active
                {
                    if let Some(p) = &self.placement {
                        let layout = p.to_dip_layout();
                        let mut next = self.config.clone();
                        next.anchor = "floating".into();
                        next.width_mode = "standard".into();
                        if let Some(m) = self.screens.all.iter().find(|m| m.handle == p.monitor) {
                            next.display = screens::identity(m).to_owned();
                        }
                        next.position = Some(layout.position);
                        next.size = Some(layout.size);
                        self.apply_config_update(next, true, ctx);
                    }
                    self.dirty = true;
                    return true;
                }
                // 非拖拽点击：流体滚动模式命中歌词行时派发 Seek 跳转
                let lx = local.x as f32 * scale;
                let ly = local.y as f32 * scale;
                if self.clock.can_seek && let Some(hit) = self.hits.iter().find(|h| h.contains(lx, ly)) {
                    let target = self.clock.target(hit.target_secs, self.config.offset_ms);
                    self.clock.seek(target, Instant::now());
                    self.dirty = true;
                    ctx.emit(LumiEvent::MediaControl(MediaControlCommand::Seek(
                        target,
                    )));
                }
            }
            OVERLAY_CAPTURE_LOST => {
                if let Some(drag) = self.drag.take() {
                    if let Some(window) = &self.window {
                        let _ = set_desktop_bounds(
                            window.hwnd(),
                            drag.start_placement.bounds,
                            false,
                        );
                    }
                    self.placement = Some(drag.start_placement);
                    self.dirty = true;
                }
            }
            _ => {}
        }
        true
    }

    fn wants_idle_tick(&self) -> bool {
        self.config.enabled
            && (self.window.is_some()
                || (self.clock.is_playing && self.source_allowed && self.lyrics.is_some())
                || self.config.can_edit_layout()
                || self.editing()
                || self.dirty)
    }

    fn tick_and_render(&mut self, now: Instant, ctx: &mut RuntimeContext<'_>) -> bool {
        if !self.config.enabled {
            return false;
        }
        if !self.should_be_awake(now) {
            self.sleep_window();
            return false;
        }

        self.refresh_power_status(now);
        self.refresh_screens(now);
        self.sync_window_mode(ctx.host);
        let Some(primary) = self.placement.as_ref().map(|p| p.monitor) else {
            return false;
        };

        if !self.sync_mirrors(ctx.host, primary) {
            return false;
        }
        let Some(placement) = self.placement.as_ref() else {
            return false;
        };

        // 低频光标检测：Alt 临时解锁穿透 + 悬浮鼠标避让
        let mut cursor = POINT::default();
        let has_cursor = unsafe { GetCursorPos(&mut cursor) }.is_ok();
        let alt_down = unsafe { GetAsyncKeyState(VK_MENU.0 as i32) } < 0;
        let inside_rect = |r: RECT, pad: i32| {
            has_cursor
                && cursor.x >= r.left - pad
                && cursor.x < r.right + pad
                && cursor.y >= r.top - pad
                && cursor.y < r.bottom + pad
        };

        let next_alt_temp = self.config.click_through
            && self.config.is_floating_layer()
            && alt_down
            && inside_rect(placement.bounds, 0);
        if next_alt_temp != self.alt_temp_unlocked {
            self.alt_temp_unlocked = next_alt_temp;
            let passthrough = self.config.click_through && !self.alt_temp_unlocked;
            if let Some(window) = &self.window {
                let _ = window.set_mouse_passthrough(passthrough);
                self.last_passthrough = Some(passthrough);
            }
            self.dirty = true;
        }

        // 鼠标避让（仅 floating 层级，按住 Alt 或拖动时暂停避让）
        let dodging = self.config.hover_dodge
            && self.config.is_floating_layer()
            && !alt_down
            && self.drag.is_none()
            && inside_rect(placement.bounds, to_pixels(DODGE_BUFFER_DIP, placement.dpi));
        let target_dodge = if dodging { DODGE_MIN_OPACITY } else { 1.0 };
        let dodge_animating = (self.dodge_opacity - target_dodge).abs() > 0.01;
        if dodge_animating {
            let dt = self
                .last_frame_at
                .map_or(0.016, |last| now.duration_since(last).as_secs_f32())
                .clamp(0.0, 0.05);
            let k = 1.0 - (-dt * 12.0).exp();
            self.dodge_opacity += (target_dodge - self.dodge_opacity) * k;
            if (self.dodge_opacity - target_dodge).abs() <= 0.01 {
                self.dodge_opacity = target_dodge;
            }
            self.dirty = true;
        }

        // V3 玻璃悬停工具条轮询（非穿透、或解锁/Alt 临时解锁时响应）
        let allow_toolbar = !self.fullscreen && (!self.config.click_through
            || self.config.can_edit_layout()
            || self.alt_temp_unlocked);
        let light_mode = self.effective_light();
        let hwnd = self.window.as_ref().map(|w| w.hwnd());
        if let Some(updated) = self.editor.poll(
            placement,
            hwnd,
            &self.config,
            light_mode,
            allow_toolbar,
            self.drag.is_some(),
        ) {
            self.apply_config_update(updated, false, ctx);
        }
        if self.editor.take_calibrate_request() {
            if self.clock.progress.is_some() {
                self.clock.align_sample();
                self.dirty = true;
            } else {
                self.auto_calibrate_from_hint(now, true);
            }
        }

        // 计算 900ms 静音柔退系数（编辑态期间不静音隐退）
        let quiet_alpha = if self.editing() {
            self.quiet_since = None;
            1.0
        } else if let Some(since) = self.quiet_since {
            let elapsed_ms = now.duration_since(since).as_millis();
            if elapsed_ms >= QUIET_FADE_MS {
                0.0
            } else {
                let fade = ((QUIET_FADE_MS - elapsed_ms) as f32 / 250.0).clamp(0.0, 1.0);
                self.dirty = true;
                fade
            }
        } else {
            1.0
        };

        let show_frame = (self.config.can_edit_layout()
            && (self.editor.visible() || self.drag.is_some()))
            || self.alt_temp_unlocked;
        let has_content = self.lyrics.is_some() && self.source_allowed && quiet_alpha > 0.0;
        let should_show = has_content || show_frame || self.editing();

        if !has_content {
            for copy in &mut self.screens.mirrors {
                copy.window.set_visible(false);
            }
        }
        if !should_show {
            if let Some(window) = &mut self.window {
                window.set_visible(false);
            }
            // 解锁但没有内容时继续保留鼠标命中窗口，释放隐藏的歌词位图和绘制设备。
            if self.device.take().is_some() {
                self.engine = LyricsEngine::new();
                for copy in &mut self.screens.mirrors {
                    copy.engine = LyricsEngine::new();
                }
                self.last_frame_at = None;
            }
            self.dirty = false;
            return false;
        }

        // 使用同一帧的时钟快照驱动全部屏幕。静态行只在换行和交互时重绘。
        let pos_secs = self.effective_pos_secs(now);
        let active = self
            .lyrics
            .as_ref()
            .and_then(|l| l.active_index_at(pos_secs));
        let line = active.and_then(|i| self.lyrics.as_ref()?.lines.get(i));
        let (cadence, hold) = line.map_or((None, None), |line| {
            let schedule = refresh_interval(&self.config, line, pos_secs);
            // 无逐字时间的长间隔，亮完后仅保留原画面。带持续动画的样式继续运行。
            if line.spans.is_empty() && pos_secs - line.t >= 3.0
                && !line.is_interlude
                && !matches!(self.config.style.as_str(), "cinema" | "vinyl_ribbon" | "kinetic")
                && let (Some(lyrics), Some(i)) = (self.lyrics.as_ref(), active)
                && lyrics.line_progress_at(i, pos_secs, self.clock.duration_secs()) >= 1.0
            {
                return (None, Some(0));
            }
            schedule
        });
        let changed = active != self.last_line || hold != self.last_hold;
        let playing = self.clock.is_playing && has_content;
        let moving = playing && cadence.is_some();
        let mut interval = if self.dirty || changed {
            NORMAL_FRAME_INTERVAL
        } else {
            cadence.unwrap_or(NORMAL_FRAME_INTERVAL)
        };
        if self.config.battery_saver && self.on_battery {
            interval = interval.max(BATTERY_FRAME_INTERVAL);
        }
        if self.device.is_some() && !self.dirty && !changed && !moving {
            return dodge_animating;
        }
        if self
            .last_frame_at
            .is_some_and(|last| now.duration_since(last) < interval)
        {
            return true;
        }
        self.last_line = active;
        self.last_hold = hold;
        let dt_secs = self
            .last_frame_at
            .map_or(0.016, |last| now.duration_since(last).as_secs_f32())
            .clamp(0.0, 0.05);
        self.last_frame_at = Some(now);
        self.dirty = false;

        if self.device.is_none() {
            match Device::new() {
                Ok(dev) => self.device = Some(dev),
                Err(error) => {
                    eprintln!("Unable to create D2D device for desktop lyrics: {error}");
                    self.window_failed = true;
                    return false;
                }
            }
        }

        let duration_secs = self.clock.duration_secs();
        let elapsed_secs = now.duration_since(self.started_at).as_secs_f32();
        let effective_opacity =
            (self.config.opacity * self.dodge_opacity * quiet_alpha).clamp(0.0, 1.0);
        let style = &self.config.style;
        let render_mode = &self.config.render_mode;
        let align = &self.config.align;
        let font_size = self.config.font_size as f32;
        let show_translation = self.config.show_translation;
        let is_playing = self.clock.is_playing;
        let accent_rgb = self.accent_rgb;
        let lit_color_rgb = self.config.lit_color_rgb;
        let dim_color_rgb = self.config.dim_color_rgb;
        let artwork = self.artwork.as_ref();
        let hover_point = self.hover_point;
        let lyrics_ref = self.lyrics.as_deref();
        let alt_temp = self.alt_temp_unlocked;

        let Some(window) = &mut self.window else {
            return false;
        };
        let Some(device) = &mut self.device else {
            return false;
        };

        let mut frame_out = None;
        let draw_once = |window: &mut OverlayWindow,
                         device: &Device,
                         engine: &mut LyricsEngine,
                         mirror: bool,
                         out_slot: &mut Option<lumi_lyrics::LyricsFrameOutput>| {
            window.draw(device, |canvas, width, height| {
                let input = LyricsFrameInput {
                    width,
                    height,
                    style,
                    render_mode,
                    align,
                    font_size,
                    opacity: if mirror { self.config.opacity * quiet_alpha } else { effective_opacity },
                    show_translation,
                    light_mode,
                    accent_rgb,
                    lit_color_rgb,
                    dim_color_rgb,
                    artwork,
                    lyrics: lyrics_ref,
                    pos_secs,
                    duration_secs,
                    is_playing,
                    dt_secs,
                    elapsed_secs,
                    hover_point: if mirror { None } else { hover_point },
                };
                if has_content {
                    *out_slot = Some(engine.draw(canvas, &input)?);
                }
                if show_frame && !mirror {
                    draw_drag_frame(canvas, width, height, alt_temp)?;
                }
                Ok(())
            })
        };

        let mut render = |window: &mut OverlayWindow,
                          engine: &mut LyricsEngine,
                          mirror,
                          output: &mut _| {
            let mut result = draw_once(window, device, engine, mirror, output);
            if let Err(error) = &result {
                window.release_surface();
                if Device::is_loss(error.code()) && device.recreate_if_lost(error.code()).is_ok() {
                    result = draw_once(window, device, engine, mirror, output);
                }
            }
            window.set_visible(result.is_ok());
            if let Err(error) = result {
                eprintln!("Desktop lyrics draw failed: {error}");
            }
        };
        if !self.fullscreen {
            render(window, &mut self.engine, false, &mut frame_out);
        }
        if has_content {
            for copy in self.screens.mirrors.iter_mut().filter(|copy| !copy.hidden) {
                let mut output = None;
                render(&mut copy.window, &mut copy.engine, true, &mut output);
                self.dirty |= output.is_some_and(|frame| frame.animating);
            }
        }

        let mut keep_animating = dodge_animating || moving || self.dirty;
        if let Some(out) = frame_out {
            self.hits = if self.clock.can_seek { out.hits } else { Vec::new() };
            keep_animating |= out.animating;
            if out.animating {
                self.dirty = true;
            }
        } else {
            self.hits.clear();
        }
        if let Some(since) = self.quiet_since
            && now.duration_since(since).as_millis() < QUIET_FADE_MS
        {
            keep_animating = true;
        }
        keep_animating
    }
}

/// 停顿用已完成的字数标识。进入和离开停顿各绘制一次，跳转到不同停顿也能更新。
fn refresh_interval(
    config: &DesktopLyrics,
    line: &lumi_core::lyrics::LyricsLine,
    pos: f32,
) -> (Option<Duration>, Option<usize>) {
    if line.is_interlude || matches!(config.style.as_str(), "cinema" | "vinyl_ribbon" | "kinetic") {
        return (Some(NORMAL_FRAME_INTERVAL), None);
    }
    if config.render_mode != "yrc" {
        // 长行需要持续平移，为窄窗口和大字号预留空间。
        let width = config.size.map_or(400.0, |size| size[0]);
        let scrolling =
            line.text.chars().count() as f32 * config.font_size as f32 * 1.4 > width - 80.0;
        return (scrolling.then_some(Duration::from_millis(32)), None);
    }
    let ms = (pos * 1000.0) as u32;
    if config.style == "fluid" && line.bg_spans.last().is_some_and(|s| s.end_ms > ms) {
        return (Some(NORMAL_FRAME_INTERVAL), None);
    }
    if !line.spans.is_empty() {
        let index = line.spans.partition_point(|span| span.end_ms <= ms);
        let Some(span) = line.spans.get(index).filter(|span| span.start_ms <= ms) else {
            return (None, Some(index));
        };
        match span.end_ms.saturating_sub(span.start_ms) {
            0..250 => return (Some(NORMAL_FRAME_INTERVAL), None),
            1500.. => return (Some(Duration::from_millis(64)), None),
            _ => {}
        }
    }
    (Some(Duration::from_millis(32)), None)
}

fn cursor_for_edges(h: ResizeEdge, v: ResizeEdge) -> OverlayCursor {
    match (h, v) {
        (ResizeEdge::Start, ResizeEdge::Start) | (ResizeEdge::End, ResizeEdge::End) => {
            OverlayCursor::SizeNwse
        }
        (ResizeEdge::Start, ResizeEdge::End) | (ResizeEdge::End, ResizeEdge::Start) => {
            OverlayCursor::SizeNesw
        }
        (ResizeEdge::Start | ResizeEdge::End, ResizeEdge::None) => OverlayCursor::SizeWe,
        (ResizeEdge::None, ResizeEdge::Start | ResizeEdge::End) => OverlayCursor::SizeNs,
        (ResizeEdge::None, ResizeEdge::None) => OverlayCursor::Move,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_core::event::MediaSessionInfo;
    use windows::Win32::Graphics::Gdi::HMONITOR;

    fn sample_media(title: &str, artist: &str, is_playing: bool) -> MediaSessionInfo {
        MediaSessionInfo {
            title: title.into(),
            artist: artist.into(),
            album: String::new(),
            lyric: None,
            is_playing,
            is_video: false,
            can_seek: false,
            accent_rgb: None,
            artwork: None,
            source_app: "QQMusic.exe".into(),
            song_id: None,
            volume: None,
        }
    }

    #[test]
    fn local_clock_advances_freezes_and_resets_without_smtc_progress() {
        let mut module = DesktopLyricsModule::default();
        module.config.enabled = true;

        let base = Instant::now();
        let events = crate::host::EventSink::new(0);
        let cfg = AppConfig::default();
        let path = std::path::PathBuf::new();
        let mut ctx = RuntimeContext {
            host: windows::Win32::Foundation::HWND::default(),
            config: &cfg,
            config_path: &path,
            events: &events,
        };

        // 播放无 timeline 的歌曲（模拟 QQMusic）
        module.on_event(
            &LumiEvent::MediaUpdated(Some(sample_media("遇见", "孙燕姿", true))),
            &mut ctx,
        );
        assert!(module.clock.progress.is_none());
        let t0 = module.clock.local_started_at.expect("clock should start on play");
        let p1 = module.effective_pos_secs(t0 + Duration::from_millis(1200));
        assert!((p1 - 1.2).abs() < 0.05, "expected ~1.2s, got {p1}");

        // 暂停应冻结进度
        module.on_event(
            &LumiEvent::MediaUpdated(Some(sample_media("遇见", "孙燕姿", false))),
            &mut ctx,
        );
        assert!(module.clock.local_started_at.is_none());
        let frozen_a = module.effective_pos_secs(base + Duration::from_secs(5));
        let frozen_b = module.effective_pos_secs(base + Duration::from_secs(10));
        assert!((frozen_a - frozen_b).abs() < 0.001);

        // 切歌应归零并重新计时
        module.on_event(
            &LumiEvent::MediaUpdated(Some(sample_media("晴天", "周杰伦", true))),
            &mut ctx,
        );
        assert_eq!(module.clock.local_elapsed, Duration::ZERO);
        let t1 = module.clock.local_started_at.expect("clock should restart on track change");
        let p_new = module.effective_pos_secs(t1 + Duration::from_millis(500));
        assert!((p_new - 0.5).abs() < 0.05, "expected ~0.5s, got {p_new}");
    }

    #[test]
    fn sync_window_mode_preserves_placement_while_dragging() {
        let mut module = DesktopLyricsModule::default();
        module.config.enabled = true;
        module.config.drag_unlocked = true;
        module.config.anchor = "floating".into();
        module.config.width_mode = "standard".into();

        let moved = RECT {
            left: 320,
            top: 240,
            right: 940,
            bottom: 348,
        };
        let p = LyricsPlacement {
            monitor: HMONITOR::default(),
            monitor_name: r"\\.\DISPLAY1".into(),
            work: RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            },
            screen: RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            dpi: 96,
            bounds: moved,
        };
        module.placement = Some(p.clone());
        module.drag = Some(LyricsDrag::begin(&p, POINT { x: 100, y: 40 }));

        module.sync_window_mode(windows::Win32::Foundation::HWND::default());
        assert_eq!(module.placement.as_ref().unwrap().bounds, moved);
    }

    #[test]
    fn auto_calibrate_matches_hint_and_picks_nearest_repeat() {
        use lumi_core::lyrics::{LyricFormat, LyricsLine};
        let mut module = DesktopLyricsModule::default();
        module.config.enabled = true;
        module.clock.is_playing = true;
        module.clock.track_key = Some(("遇见".into(), "孙燕姿".into()));
        module.lyrics = Some(Arc::new(SharedLyrics {
            title: "遇见".into(),
            artist: "孙燕姿".into(),
            format: LyricFormat::LineSynced,
            lines: vec![
                LyricsLine {
                    t: 12.0,
                    text: "我听见风来自地铁和人海".into(),
                    spans: vec![],
                    translation: None,
                    bg_vocal: None,
                    bg_spans: Vec::new(),
                    is_duet: false,
                    is_interlude: false,
                },
                LyricsLine {
                    t: 48.0,
                    text: "我遇见谁会有怎样的对白".into(),
                    spans: vec![],
                    translation: None,
                    bg_vocal: None,
                    bg_spans: Vec::new(),
                    is_duet: false,
                    is_interlude: false,
                },
                LyricsLine {
                    t: 128.0,
                    text: "我遇见谁会有怎样的对白".into(),
                    spans: vec![],
                    translation: None,
                    bg_vocal: None,
                    bg_spans: Vec::new(),
                    is_duet: false,
                    is_interlude: false,
                },
            ],
        }));

        let now = Instant::now();
        module.clock.local_elapsed = Duration::from_secs(115);
        module.clock.local_started_at = Some(now);
        module.clock.last_lyric_hint = Some("♪ 我遇见谁 会有怎样的对白".into());

        assert!(module.auto_calibrate_from_hint(now, false));
        let calibrated = module.effective_pos_secs(now);
        assert!((calibrated - 128.0).abs() < 0.05, "expected 128.0s, got {calibrated}");
    }

    #[test]
    fn sustained_note_and_pause_frame_budget() {
        use lumi_core::lyrics::{LyricsLine, TimedSpan};
        let mut cfg = DesktopLyrics::default();
        let line = LyricsLine {
            text: "延音".into(),
            t: 0.0,
            spans: vec![
                TimedSpan {
                    from: 0,
                    to: 3,
                    start_ms: 0,
                    end_ms: 10_000,
                },
                TimedSpan {
                    from: 3,
                    to: 6,
                    start_ms: 12_000,
                    end_ms: 12_200,
                },
            ],
            translation: None,
            bg_vocal: None,
            bg_spans: Vec::new(),
            is_duet: false,
            is_interlude: false,
        };
        let mut last = None;
        let mut frames = [0; 3];
        let mut held = None;
        for ms in (0..12_200u64).step_by(16) {
            let (interval, hold) = refresh_interval(&cfg, &line, ms as f32 / 1000.0);
            if hold != held
                || interval.is_some_and(|d| last.is_none_or(|t| Duration::from_millis(ms - t) >= d))
            {
                frames[usize::from(ms >= 10_000) + usize::from(ms >= 12_000)] += 1;
                last = Some(ms);
                held = hold;
            }
        }
        assert_eq!(frames, [157, 1, 13]);
        if let Ok(mode) = std::env::var("LUMI_LYRICS_HOLD_BENCH") {
            let lyrics = SharedLyrics {
                format: lumi_core::lyrics::LyricFormat::WordSynced,
                lines: vec![line.clone()],
                ..Default::default()
            };
            let mut engine = LyricsEngine::new();
            let surface = lumi_render::offscreen::OffscreenSurface::new(400, 120).unwrap();
            let mut pixels = vec![0; 400 * 120 * 4];
            let mut previous = None;
            let mut animating = true;
            let mut count = 0;
            let mut phase = None;
            for ms in (0..12_200u64).step_by(16) {
                let pos = ms as f32 / 1000.0;
                let (cadence, hold) = refresh_interval(&cfg, &line, pos);
                let dt = Duration::from_millis(ms - previous.unwrap_or(0));
                if mode == "adaptive"
                    && !animating
                    && phase == hold
                    && cadence.is_none_or(|interval| dt < interval)
                {
                    continue;
                }
                phase = hold;
                previous = Some(ms);
                count += 1;
                surface
                    .draw_rgba(96, &mut pixels, |canvas| {
                        let input = LyricsFrameInput {
                            width: 400.0,
                            height: 120.0,
                            style: "focus",
                            render_mode: "yrc",
                            align: "center",
                            font_size: 23.0,
                            opacity: 1.0,
                            show_translation: true,
                            light_mode: false,
                            accent_rgb: None,
                            lit_color_rgb: None,
                            dim_color_rgb: None,
                            artwork: None,
                            lyrics: Some(&lyrics),
                            pos_secs: pos,
                            duration_secs: Some(12.2),
                            is_playing: true,
                            dt_secs: dt.as_secs_f32().min(0.05),
                            elapsed_secs: pos,
                            hover_point: None,
                        };
                        animating = engine.draw(canvas, &input)?.animating;
                        Ok(())
                    })
                    .unwrap();
            }
            eprintln!("{mode} {count} frames");
            assert!(pixels.chunks_exact(4).any(|p| p[3] > 0));
        }
        cfg.render_mode = "lrc".into();
        assert_eq!(refresh_interval(&cfg, &line, 1.0), (None, None));
    }

    #[test]
    fn smart_sleep_releases_idle_window_and_disables_idle_tick() {
        use lumi_core::lyrics::{LyricFormat, LyricsLine};
        let mut module = DesktopLyricsModule::default();
        module.config.enabled = true;
        let now = Instant::now();

        // 未播放且未解锁布局 -> 智能休眠，不请求空闲定时器
        assert!(!module.should_be_awake(now));
        assert!(!module.wants_idle_tick());

        // 开始播放并有歌词 -> 唤醒
        module.clock.is_playing = true;
        module.source_allowed = true;
        module.lyrics = Some(Arc::new(SharedLyrics {
            title: "星轨".into(),
            artist: "Lumi".into(),
            format: LyricFormat::LineSynced,
            lines: vec![LyricsLine {
                t: 1.0,
                text: "第一句".into(),
                spans: vec![],
                translation: None,
                bg_vocal: None,
                bg_spans: Vec::new(),
                is_duet: false,
                is_interlude: false,
            }],
        }));
        assert!(module.should_be_awake(now));
        assert!(module.wants_idle_tick());

        // 暂停且超过静音柔退时长 -> 再次休眠
        module.clock.is_playing = false;
        module.quiet_since = Some(now);
        assert!(module.should_be_awake(now + Duration::from_millis(300)));
        assert!(!module.should_be_awake(now + Duration::from_millis(1200)));

        // 解锁布局摆位时保持唤醒方便拖放
        module.config.drag_unlocked = true;
        module.config.anchor = "floating".into();
        module.config.width_mode = "standard".into();
        assert!(module.should_be_awake(now + Duration::from_millis(1200)));
        assert!(module.wants_idle_tick());
    }
}
