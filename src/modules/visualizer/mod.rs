mod editor;

use std::time::{Duration, Instant};

use lumi_core::{
    config::{AppConfig, Visualizer},
    display::{Monitor, monitor_info, monitors, to_pixels},
};
use lumi_render::{
    device::Device,
    window::{OverlayCursor, OverlayWindow},
};
use lumi_visualizer::{
    VisualizerState, attach_to_desktop, draw_drag_frame, draw_visualizer, set_desktop_bounds,
};
use windows::{
    Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO},
        UI::{
            HiDpi::{GetDpiForMonitor, GetDpiForSystem, MDT_EFFECTIVE_DPI},
            WindowsAndMessaging::GetCursorPos,
        },
    },
    core::Result as WinResult,
};

pub(crate) const SPECTRUM_IDLE_TIMER: usize = 14;

#[derive(Default)]
pub struct DesktopSpectrum {
    editor: editor::Editor,
    quiet_since: Option<Instant>,
    next_audio_frame: Option<Instant>,
    last_draw_at: Option<Instant>,
    last_draw_cost: Duration,
    pending_audio_redraw: bool,
    pub state: VisualizerState,
    pub window: Option<OverlayWindow>,
    pub tick: Option<Instant>,
    pub window_failed: bool,
    pub placement: Option<SpectrumPlacement>,
    pub drag: Option<SpectrumDrag>,
}

impl DesktopSpectrum {
    // 音频事件可能成批到达；过载或灵动岛拖动期间按动态节流合成最新状态，避免抢占主岛帧预算。
    pub(crate) fn audio_frame_due(&self, now: Instant, island_dragging: bool) -> bool {
        if island_dragging {
            let Some(last) = self.last_draw_at else {
                return true;
            };
            let drag_interval = (self.last_draw_cost * 6)
                .clamp(Duration::from_millis(33), Duration::from_millis(66));
            return now.saturating_duration_since(last) >= drag_interval;
        }
        self.next_audio_frame.is_none_or(|next| now >= next)
    }

    pub(crate) fn estimated_draw_cost(&self) -> Duration {
        if self.last_draw_cost.is_zero() {
            Duration::from_millis(2)
        } else {
            self.last_draw_cost
        }
    }

    pub(crate) fn mark_pending_audio_redraw(&mut self) {
        self.pending_audio_redraw = true;
    }

    pub(crate) fn has_pending_audio_redraw(&self) -> bool {
        self.pending_audio_redraw
    }

    pub(crate) fn hide_tools(&mut self) {
        self.editor.hide();
        self.drag = None;
    }

    pub(crate) fn poll_tools(
        &mut self,
        monitor: HMONITOR,
        config: &Visualizer,
        light: bool,
    ) -> Option<Visualizer> {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE, ReleaseCapture};
        if self.drag.is_some() && unsafe { GetAsyncKeyState(VK_ESCAPE.0 as i32) } < 0 {
            self.cancel_drag();
            let _ = unsafe { ReleaseCapture() };
        }
        // 静音隐退模式下可能尚未创建频谱窗口；按当前显示器计算落位以允许悬停呼出面板。
        let placement = match &self.placement {
            Some(placement) => placement.clone(),
            None => {
                let placement = SpectrumPlacement::for_monitor(monitor, config).ok()?;
                self.placement = Some(placement.clone());
                placement
            }
        };
        let hwnd = self.window.as_ref().map(|window| window.hwnd());
        self.editor
            .poll(&placement, hwnd, config, light, self.drag.is_some())
    }

    pub(crate) fn editing(&self) -> bool {
        self.editor.open || self.drag.is_some()
    }

    pub(crate) fn tools_visible(&self) -> bool {
        self.editor.visible()
    }

    // 短暂断流不销毁窗口，编辑期间始终保留可操作的预览。
    pub(crate) fn visible_at(&mut self, breathing: bool, now: Instant) -> bool {
        if self.state.active || breathing || self.editing() {
            self.quiet_since = None;
            return true;
        }
        let Some(start) = self.quiet_since.or_else(|| self.window.as_ref().map(|_| now)) else {
            return false;
        };
        self.quiet_since = Some(start);
        now.duration_since(start).as_millis() < 900
    }

    pub fn draw(
        &mut self,
        host: HWND,
        monitor: HMONITOR,
        config: &AppConfig,
        shared_device: &mut Option<Device>,
        island: Option<&mut OverlayWindow>,
        light_mode: bool,
    ) -> WinResult<()> {
        let unlocked = config.visualizer.can_edit_layout();
        if self.placement.is_none() {
            let placement = SpectrumPlacement::for_monitor(monitor, &config.visualizer)?;
            if let Some(window) = &self.window {
                set_desktop_bounds(window.hwnd(), placement.bounds, false)?;
            }
            self.placement = Some(placement);
        }
        let created_window = self.window.is_none();
        if created_window {
            let bounds = self.placement.as_ref().unwrap().bounds;
            let window = if unlocked {
                OverlayWindow::new_interactive_desktop(host, bounds)?
            } else {
                OverlayWindow::new_background(host, bounds)?
            };
            if config.general.exclude_from_capture {
                // Display affinity requires a top-level HWND.
                window.capture_excluded(true)?;
            }
            if config.visualizer.topmost {
                window.set_topmost(true)?;
            } else {
                attach_to_desktop(window.hwnd(), unlocked)?;
            }
            self.window = Some(window);
        }

        if shared_device.is_none() {
            *shared_device = Some(Device::new()?);
        }
        let device = shared_device.as_mut().unwrap();
        let window = self.window.as_mut().unwrap();
        let started = Instant::now();
        let draw = |window: &mut OverlayWindow, device: &Device| {
            window.draw(device, |canvas, width, height| {
                if let Some(start) = self.quiet_since {
                    let mut faded = config.visualizer.clone();
                    faded.opacity *= ((0.9 - start.elapsed().as_secs_f32()) / 0.25).clamp(0., 1.);
                    draw_visualizer(canvas, width, height, &self.state, &faded, light_mode)?;
                } else {
                    draw_visualizer(canvas, width, height, &self.state, &config.visualizer, light_mode)?;
                }
                if unlocked && (self.editor.visible() || self.drag.is_some()) {
                    draw_drag_frame(canvas, width, height)?;
                }
                Ok(())
            })
        };
        if let Err(error) = draw(window, device) {
            window.release_surface();
            if Device::is_loss(error.code()) {
                if let Some(island) = island {
                    island.release_surface();
                }
                device.recreate_if_lost(error.code())?;
            } else {
                return Err(error);
            }
            draw(window, device)?;
        }
        window.set_visible(true);
        let cost = started.elapsed();
        self.last_draw_at = Some(started);
        // 首次建窗包含交换链初始化与首次 Commit，不计入稳态帧耗时估算。
        if !created_window {
            self.last_draw_cost = if self.last_draw_cost.is_zero() {
                cost
            } else {
                // 平滑单帧绘制耗时，避免偶发抖动导致调度余量估算失真。
                (self.last_draw_cost * 3 + cost) / 4
            };
        }
        self.pending_audio_redraw = false;
        if self.state.active && config.visualizer.bar_count > 64 {
            let interval = (cost * 2).clamp(Duration::from_millis(12), Duration::from_millis(50));
            self.next_audio_frame = Some(started + interval);
        } else {
            self.next_audio_frame = None;
        }
        Ok(())
    }

    pub fn begin_drag(&mut self, offset: POINT, anchor_screen_bottom: bool) {
        if let Some(placement) = self.placement.clone() {
            let width = (placement.bounds.right - placement.bounds.left).max(1);
            let height = (placement.bounds.bottom - placement.bounds.top).max(1);
            let grip = to_pixels(9.0, placement.dpi).max(1);
            let scale = 96.0 / placement.dpi as f32;
            self.drag = Some(SpectrumDrag {
                start: placement.bounds,
                start_placement: placement,
                start_size_dip: [width as f32 * scale, height as f32 * scale],
                grab_ratio: [
                    (offset.x as f32 / width as f32).clamp(0.0, 1.0),
                    (offset.y as f32 / height as f32).clamp(0.0, 1.0),
                ],
                offset,
                horizontal: ResizeEdge::at(offset.x, width, grip),
                vertical: ResizeEdge::at(offset.y, height, grip),
                active: false,
                anchor_screen_bottom,
            });
        }
    }

    pub fn move_drag(&mut self) -> bool {
        let Some(drag) = self.drag.as_mut() else {
            return false;
        };
        let Some(current_placement) = self.placement.clone() else {
            return false;
        };
        let mut cursor = POINT::default();
        if unsafe { GetCursorPos(&mut cursor) }.is_err() {
            return false;
        }
        let delta = POINT {
            x: cursor.x - drag.offset.x - drag.start.left,
            y: cursor.y - drag.offset.y - drag.start.top,
        };
        if !drag.active
            && delta.x.abs().max(delta.y.abs()) < to_pixels(3.0, drag.start_placement.dpi).max(1)
        {
            return false;
        }
        drag.active = true;
        let before = current_placement.bounds;
        let before_dpi = current_placement.dpi;
        let (next_placement, bounds) = if drag.is_moving() {
            let all_monitors = monitors();
            drag.move_bounds_across_monitors(&all_monitors, cursor)
                .unwrap_or_else(|| {
                    let mut p = drag.start_placement.clone();
                    p.bounds = drag.start;
                    let b = drag.bounds(&p, delta);
                    (p, b)
                })
        } else {
            let mut p = drag.start_placement.clone();
            p.bounds = drag.start;
            let b = drag.bounds(&p, delta);
            (p, b)
        };
        if let Some(placement) = &mut self.placement {
            placement.monitor = next_placement.monitor;
            placement.monitor_name = next_placement.monitor_name;
            placement.work = next_placement.work;
            placement.screen = next_placement.screen;
            placement.dpi = next_placement.dpi;
        }
        self.move_window(bounds);
        self.placement.as_ref().is_some_and(|placement| {
            dimensions(before) != dimensions(placement.bounds) || before_dpi != placement.dpi
        })
    }

    pub fn move_window(&mut self, bounds: RECT) {
        let (Some(window), Some(placement)) = (&self.window, &mut self.placement) else {
            return;
        };
        match set_desktop_bounds(window.hwnd(), bounds, false) {
            Ok(()) => placement.bounds = bounds,
            Err(error) => eprintln!("Unable to move the desktop spectrum: {error}"),
        }
    }

    pub fn finish_drag(&mut self) -> Option<SpectrumLayoutChange> {
        self.move_drag();
        let drag = self.drag.take()?;
        let placement = self.placement.as_ref()?;
        let moved_or_resized = drag.start != placement.bounds
            || drag.start_placement.monitor_name != placement.monitor_name;
        moved_or_resized.then(|| SpectrumLayoutChange {
            position: placement.position(),
            size: (!drag.is_moving() && dimensions(drag.start) != dimensions(placement.bounds))
                .then(|| {
                    let (width, height) = dimensions(placement.bounds);
                    let scale = 96.0 / placement.dpi as f32;
                    [width as f32 * scale, height as f32 * scale]
                }),
            monitor: placement.monitor,
            monitor_name: (!placement.monitor_name.is_empty())
                .then(|| placement.monitor_name.clone()),
        })
    }

    pub fn cancel_drag(&mut self) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        let bounds = drag.start_placement.bounds;
        self.placement = Some(drag.start_placement);
        self.move_window(bounds);
        true
    }

    /// 根据当前悬停或拖拽边缘自动更新鼠标游标形态。
    pub fn update_hover_cursor(&self, local: POINT, unlocked: bool) {
        let Some(window) = &self.window else {
            return;
        };
        let cursor = if !unlocked {
            OverlayCursor::Arrow
        } else if let Some(drag) = &self.drag {
            cursor_for_edges(drag.horizontal, drag.vertical)
        } else if let Some(placement) = &self.placement {
            let width = (placement.bounds.right - placement.bounds.left).max(1);
            let height = (placement.bounds.bottom - placement.bounds.top).max(1);
            let grip = to_pixels(9.0, placement.dpi).max(1);
            let h = ResizeEdge::at(local.x, width, grip);
            let v = ResizeEdge::at(local.y, height, grip);
            cursor_for_edges(h, v)
        } else {
            OverlayCursor::Arrow
        };
        window.set_cursor(cursor);
    }

    pub fn reset_cursor(&self) {
        if let Some(window) = &self.window {
            window.set_cursor(OverlayCursor::Arrow);
        }
    }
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

#[derive(Clone, Debug)]
pub struct SpectrumPlacement {
    pub monitor: HMONITOR,
    pub monitor_name: String,
    pub work: RECT,
    pub screen: RECT,
    pub dpi: u32,
    pub bounds: RECT,
}

impl SpectrumPlacement {
    pub fn for_monitor(monitor: HMONITOR, config: &Visualizer) -> WinResult<Self> {
        if let Some(info) = monitor_info(monitor) {
            let mut placement = Self::for_config(info.work, info.area, info.dpi, config);
            placement.monitor = info.handle;
            placement.monitor_name = info.name;
            return Ok(placement);
        }
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
            return Err(windows::core::Error::from_win32());
        }
        let (mut dpi, mut dpi_y) = (96, 96);
        if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y) }.is_err() {
            dpi = unsafe { GetDpiForSystem() }.max(96);
        }
        let mut placement = Self::for_config(info.rcWork, info.rcMonitor, dpi, config);
        placement.monitor = monitor;
        Ok(placement)
    }

    pub fn for_config(work: RECT, screen: RECT, dpi: u32, config: &Visualizer) -> Self {
        use lumi_core::config::SpectrumSizeMode;

        let area = if config.anchor == "screen_bottom" { screen } else { work };
        let available = (area.right - area.left).max(1);
        let [width, height] = config.size.unwrap_or([480.0, config.height_px]);
        let width = to_pixels(width, dpi);
        let height = to_pixels(height, dpi);
        let width = width.clamp(1, available);
        let height = height.clamp(1, (area.bottom - area.top).max(1));
        let mut placement = Self {
            monitor: HMONITOR::default(),
            monitor_name: String::new(),
            work: area,
            screen,
            dpi,
            bounds: RECT { left: 0, top: 0, right: width, bottom: height },
        };
        let top = if config.is_floating() {
            area.top + (area.bottom - area.top - height) / 2
        } else {
            area.bottom - height
        };
        let (left, top) = config.position.filter(|_| config.is_floating()).map_or(
            (area.left + (available - width) / 2, top),
            |[x, y]| (area.left.saturating_add(to_pixels(x, dpi)), area.top.saturating_add(to_pixels(y, dpi))),
        );
        placement.bounds = placement.at(left, top);
        let screen_width = (screen.right - screen.left).max(1);
        let width = match config.size_mode {
            SpectrumSizeMode::Standard => return placement,
            SpectrumSizeMode::HalfWidth => (screen_width / 2).max(1),
            SpectrumSizeMode::FullWidth => screen_width,
        };
        placement.bounds.left = screen.left + (screen_width - width) / 2;
        placement.bounds.right = placement.bounds.left + width;
        placement
    }

    pub fn at(&self, left: i32, top: i32) -> RECT {
        let width = self.bounds.right - self.bounds.left;
        let height = self.bounds.bottom - self.bounds.top;
        let left = left.clamp(self.work.left, self.work.right - width);
        let top = top.clamp(self.work.top, self.work.bottom - height);
        RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        }
    }

    pub fn position(&self) -> [f32; 2] {
        let scale = 96.0 / self.dpi as f32;
        [
            (self.bounds.left - self.work.left) as f32 * scale,
            (self.bounds.top - self.work.top) as f32 * scale,
        ]
    }
}

pub struct SpectrumDrag {
    start: RECT,
    start_placement: SpectrumPlacement,
    start_size_dip: [f32; 2],
    grab_ratio: [f32; 2],
    offset: POINT,
    horizontal: ResizeEdge,
    vertical: ResizeEdge,
    active: bool,
    anchor_screen_bottom: bool,
}

pub struct SpectrumLayoutChange {
    pub position: [f32; 2],
    pub size: Option<[f32; 2]>,
    pub monitor: HMONITOR,
    pub monitor_name: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ResizeEdge {
    None,
    Start,
    End,
}

impl ResizeEdge {
    fn at(offset: i32, length: i32, grip: i32) -> Self {
        let grip = grip.min(length / 3);
        if offset < grip { Self::Start }
        else if offset >= length - grip { Self::End }
        else { Self::None }
    }

    fn resize(self, start: i32, end: i32, delta: i32, low: i32, high: i32, minimum: i32) -> (i32, i32) {
        let minimum = minimum.min(end - start);
        match self {
            Self::None => (start, end),
            Self::Start => ((start + delta).clamp(low, end - minimum), end),
            Self::End => (start, (end + delta).clamp(start + minimum, high)),
        }
    }
}

impl SpectrumDrag {
    fn is_moving(&self) -> bool {
        self.horizontal == ResizeEdge::None && self.vertical == ResizeEdge::None
    }

    /// 参考桌面小组件跨屏交互：优先命中光标所在显示器，位于双屏缝隙或任务栏时吸附到最近显示器。
    fn move_bounds_across_monitors(
        &self,
        monitors: &[Monitor],
        cursor: POINT,
    ) -> Option<(SpectrumPlacement, RECT)> {
        let target = find_monitor_for_point(monitors, cursor)?;
        let area = if self.anchor_screen_bottom {
            target.area
        } else {
            target.work
        };
        let area_w = (area.right - area.left).max(1);
        let area_h = (area.bottom - area.top).max(1);
        let same_monitor = !self.start_placement.monitor_name.is_empty()
            && target.matches_name(&self.start_placement.monitor_name);
        let (w, h) = if same_monitor && target.dpi == self.start_placement.dpi {
            dimensions(self.start)
        } else {
            (
                to_pixels(self.start_size_dip[0], target.dpi).clamp(1, area_w),
                to_pixels(self.start_size_dip[1], target.dpi).clamp(1, area_h),
            )
        };
        let raw_left = if same_monitor && target.dpi == self.start_placement.dpi {
            cursor.x - self.offset.x
        } else {
            cursor.x - (w as f32 * self.grab_ratio[0]).round() as i32
        };
        let raw_top = if same_monitor && target.dpi == self.start_placement.dpi {
            cursor.y - self.offset.y
        } else {
            cursor.y - (h as f32 * self.grab_ratio[1]).round() as i32
        };
        let placement = SpectrumPlacement {
            monitor: target.handle,
            monitor_name: target.name.clone(),
            work: area,
            screen: target.area,
            dpi: target.dpi,
            bounds: RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            },
        };
        let threshold = to_pixels(8., target.dpi);
        let snap = |v: i32, min: i32, max: i32| {
            [min, min + (max - min) / 2, max]
                .into_iter()
                .find(|t| (v - t).abs() <= threshold)
                .unwrap_or(v)
        };
        let bounds = placement.at(
            snap(raw_left, area.left, area.right - w),
            snap(raw_top, area.top, area.bottom - h),
        );
        Some((placement, bounds))
    }

    fn bounds(&self, placement: &SpectrumPlacement, delta: POINT) -> RECT {
        let start = self.start;
        let area = placement.work;
        if self.is_moving() {
            let threshold = to_pixels(8., placement.dpi);
            let snap = |v: i32, min: i32, max: i32| {
                [min, min + (max - min) / 2, max].into_iter()
                    .find(|target| (v - target).abs() <= threshold).unwrap_or(v)
            };
            let (w, h) = dimensions(start);
            return placement.at(
                snap(start.left + delta.x, area.left, area.right - w),
                snap(start.top + delta.y, area.top, area.bottom - h),
            );
        }
        let (left, right) = self.horizontal.resize(start.left, start.right, delta.x,
            area.left, area.right, to_pixels(100.0, placement.dpi).max(1));
        let (top, bottom) = self.vertical.resize(start.top, start.bottom, delta.y,
            area.top, area.bottom, to_pixels(40.0, placement.dpi).max(1));
        RECT { left, top, right, bottom }
    }
}

fn find_monitor_for_point(monitors: &[Monitor], pt: POINT) -> Option<&Monitor> {
    if let Some(m) = monitors.iter().find(|m| {
        pt.x >= m.area.left && pt.x < m.area.right && pt.y >= m.area.top && pt.y < m.area.bottom
    }) {
        return Some(m);
    }
    monitors.iter().min_by_key(|m| {
        let dx = if pt.x < m.area.left {
            m.area.left - pt.x
        } else if pt.x > m.area.right {
            pt.x - m.area.right
        } else {
            0
        };
        let dy = if pt.y < m.area.top {
            m.area.top - pt.y
        } else if pt.y > m.area.bottom {
            pt.y - m.area.bottom
        } else {
            0
        };
        (dx as i64) * (dx as i64) + (dy as i64) * (dy as i64)
    })
}

fn dimensions(bounds: RECT) -> (i32, i32) {
    (bounds.right - bounds.left, bounds.bottom - bounds.top)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_core::config::SpectrumSizeMode;

    #[test]
    fn drag_snaps_to_center_and_edges_but_not_outside_threshold() {
        let work = RECT { left: -1200, top: 0, right: 0, bottom: 900 };
        let p = SpectrumPlacement::for_config(work, work, 96, &Visualizer::default());
        let drag = SpectrumDrag {
            start: p.bounds,
            start_placement: p.clone(),
            start_size_dip: [480., 190.],
            grab_ratio: [0.5, 0.5],
            offset: POINT::default(),
            horizontal: ResizeEdge::None,
            vertical: ResizeEdge::None,
            active: true,
            anchor_screen_bottom: false,
        };
        assert_eq!(drag.bounds(&p, POINT { x: 7, y: -6 }), p.bounds);
        let moved = drag.bounds(&p, POINT { x: 12, y: 350 });
        assert_eq!(moved.left, p.bounds.left + 12);
        assert_eq!(moved.bottom, work.bottom);
    }

    #[test]
    fn cross_screen_drag_moves_and_scales_to_target_monitor() {
        let m1 = Monitor {
            handle: HMONITOR(1 as _),
            area: RECT { left: 0, top: 0, right: 1920, bottom: 1080 },
            work: RECT { left: 0, top: 0, right: 1920, bottom: 1040 },
            dpi: 96,
            primary: true,
            name: r"\\.\DISPLAY1".into(),
            physical_displays: Vec::new(),
            shared_seams: Vec::new(),
        };
        let m2 = Monitor {
            handle: HMONITOR(2 as _),
            area: RECT { left: 1920, top: 0, right: 3840, bottom: 1080 },
            work: RECT { left: 1920, top: 0, right: 3840, bottom: 1040 },
            dpi: 144,
            primary: false,
            name: r"\\.\DISPLAY2".into(),
            physical_displays: Vec::new(),
            shared_seams: Vec::new(),
        };
        let mut p = SpectrumPlacement::for_config(m1.work, m1.area, m1.dpi, &Visualizer::default());
        p.monitor = m1.handle;
        p.monitor_name = m1.name.clone();
        let drag = SpectrumDrag {
            start: p.bounds,
            start_placement: p.clone(),
            start_size_dip: [480., 190.],
            grab_ratio: [0.5, 0.5],
            offset: POINT { x: 240, y: 95 },
            horizontal: ResizeEdge::None,
            vertical: ResizeEdge::None,
            active: true,
            anchor_screen_bottom: false,
        };
        let (target_p, bounds) = drag
            .move_bounds_across_monitors(&[m1, m2], POINT { x: 2600, y: 500 })
            .unwrap();
        assert_eq!(target_p.monitor_name, r"\\.\DISPLAY2");
        assert_eq!(target_p.dpi, 144);
        assert_eq!(dimensions(bounds), (720, 285));
        assert!(bounds.left >= 1920 && bounds.right <= 3840);
    }

    #[test]
    fn screen_width_modes_preserve_height_and_vertical_position() {
        let screen = RECT { left: -1920, top: -100, right: 0, bottom: 980 };
        let work = RECT { bottom: 930, ..screen };
        let mut config = Visualizer {
            position: Some([75.0, 40.0]),
            size: Some([420.0, 120.0]),
            drag_unlocked: true,
            ..Default::default()
        };
        let standard = SpectrumPlacement::for_config(work, screen, 144, &config).bounds;

        config.size_mode = SpectrumSizeMode::HalfWidth;
        assert_eq!(SpectrumPlacement::for_config(work, screen, 144, &config).bounds,
            RECT { left: -1440, right: -480, ..standard });
        assert!(!config.can_edit_layout());

        config.size_mode = SpectrumSizeMode::FullWidth;
        assert_eq!(SpectrumPlacement::for_config(work, screen, 144, &config).bounds,
            RECT { left: screen.left, right: screen.right, ..standard });
        assert!(!config.can_edit_layout());

        config.anchor = "above_taskbar".into();
        let bottom_aligned = SpectrumPlacement::for_config(work, screen, 144, &config).bounds;
        assert_eq!((bottom_aligned.top, bottom_aligned.bottom), (work.bottom - 180, work.bottom));

        config.anchor = "floating".into();
        config.size_mode = SpectrumSizeMode::Standard;
        assert_eq!(SpectrumPlacement::for_config(work, screen, 144, &config).bounds, standard);
        assert!(config.can_edit_layout());
    }

    #[test]
    fn corner_resize_preserves_opposite_corner_and_restores_in_dips() {
        let area = RECT { left: -1200, top: 0, right: 0, bottom: 900 };
        let config = Visualizer {
            position: Some([80.0, 60.0]),
            size: Some([400.0, 160.0]),
            ..Default::default()
        };
        let placement = SpectrumPlacement::for_config(area, area, 144, &config);
        let drag = SpectrumDrag {
            start: placement.bounds,
            start_placement: placement.clone(),
            start_size_dip: [400., 160.],
            grab_ratio: [0.0, 0.0],
            offset: POINT { x: 2, y: 2 },
            horizontal: ResizeEdge::Start,
            vertical: ResizeEdge::Start,
            active: true,
            anchor_screen_bottom: false,
        };
        let resized = drag.bounds(&placement, POINT { x: -60, y: -30 });
        assert_eq!(resized, RECT { left: -1140, top: 60, right: -480, bottom: 330 });
        let restored_config = Visualizer {
            position: Some([40.0, 40.0]),
            size: Some([440.0, 180.0]),
            ..config
        };
        assert_eq!(SpectrumPlacement::for_config(area, area, 144, &restored_config).bounds, resized);
        let clamped = drag.bounds(&placement, POINT { x: i16::MAX.into(), y: -300 });
        assert_eq!((clamped.top, clamped.right - clamped.left), (area.top, 150));
    }

    #[test]
    fn desktop_placement_centers_a_compact_spectrum_and_honors_alignment() {
        let screen = RECT { left: -1200, top: 0, right: 0, bottom: 900 };
        let work = RECT { bottom: 850, ..screen };
        let mut config = Visualizer { style: "aurora_tide".into(), ..Default::default() };
        let bounds = SpectrumPlacement::for_config(work, screen, 144, &config).bounds;
        assert_eq!(bounds, RECT { left: -960, top: 282, right: -240, bottom: 567 });
        config.anchor = "above_taskbar".into();
        let bounds = SpectrumPlacement::for_config(work, screen, 144, &config).bounds;
        assert_eq!((bounds.left, bounds.right, bounds.bottom), (-960, -240, 850));
        config.anchor = "screen_bottom".into();
        let bounds = SpectrumPlacement::for_config(work, screen, 144, &config).bounds;
        assert_eq!((bounds.top, bounds.bottom), (615, 900));
        config.position = Some([40.0, 60.0]);
        config.anchor = "floating".into();
        let bounds = SpectrumPlacement::for_config(work, screen, 144, &config).bounds;
        assert_eq!((bounds.left, bounds.right, bounds.top), (-1140, -420, 90));
    }
}
