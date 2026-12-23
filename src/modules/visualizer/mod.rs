mod editor;

use std::time::Instant;

use lumi_core::{config::{AppConfig, Visualizer}, display::to_pixels};
use lumi_render::{device::Device, window::OverlayWindow};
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
    pub state: VisualizerState,
    pub window: Option<OverlayWindow>,
    pub tick: Option<Instant>,
    pub window_failed: bool,
    pub placement: Option<SpectrumPlacement>,
    pub drag: Option<SpectrumDrag>,
}

impl DesktopSpectrum {
    // 音频事件可能成批到达；过载时只合成最新状态，给宿主输入消息留出时间。
    pub(crate) fn audio_frame_due(&self, now: Instant) -> bool {
        self.next_audio_frame.is_none_or(|next| now >= next)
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
        let placement = match self.placement {
            Some(placement) => placement,
            None => {
                let placement = SpectrumPlacement::for_monitor(monitor, config).ok()?;
                self.placement = Some(placement);
                placement
            }
        };
        let hwnd = self.window.as_ref().map(|window| window.hwnd());
        self.editor
            .poll(placement, hwnd, config, light, self.drag.is_some())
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
        let started = Instant::now();
        let unlocked = config.visualizer.can_edit_layout();
        if self.placement.is_none() {
            let placement = SpectrumPlacement::for_monitor(monitor, &config.visualizer)?;
            if let Some(window) = &self.window {
                set_desktop_bounds(window.hwnd(), placement.bounds, false)?;
            }
            self.placement = Some(placement);
        }
        if self.window.is_none() {
            let bounds = self.placement.unwrap().bounds;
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
        if self.state.active && config.visualizer.bar_count > 64 {
            use std::time::Duration;
            let cost = started.elapsed();
            let interval = (cost * 2).clamp(Duration::from_millis(12), Duration::from_millis(50));
            self.next_audio_frame = Some(started + interval);
        } else {
            self.next_audio_frame = None;
        }
        Ok(())
    }

    pub fn begin_drag(&mut self, offset: POINT) {
        if let Some(placement) = self.placement {
            let width = placement.bounds.right - placement.bounds.left;
            let height = placement.bounds.bottom - placement.bounds.top;
            let grip = to_pixels(9.0, placement.dpi).max(1);
            self.drag = Some(SpectrumDrag {
                start: placement.bounds,
                offset,
                horizontal: ResizeEdge::at(offset.x, width, grip),
                vertical: ResizeEdge::at(offset.y, height, grip),
                active: false,
            });
        }
    }

    pub fn move_drag(&mut self) -> bool {
        let (Some(drag), Some(mut placement)) = (&mut self.drag, self.placement) else {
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
        if !drag.active && delta.x.abs().max(delta.y.abs()) < to_pixels(3.0, placement.dpi).max(1) {
            return false;
        }
        drag.active = true;
        let before = placement.bounds;
        placement.bounds = drag.start;
        let bounds = drag.bounds(placement, delta);
        self.move_window(bounds);
        self.placement.is_some_and(|placement| dimensions(before) != dimensions(placement.bounds))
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
        let placement = self.placement?;
        (drag.start != placement.bounds).then(|| SpectrumLayoutChange {
            position: placement.position(),
            size: (dimensions(drag.start) != dimensions(placement.bounds)).then(|| {
                let (width, height) = dimensions(placement.bounds);
                let scale = 96.0 / placement.dpi as f32;
                [width as f32 * scale, height as f32 * scale]
            }),
        })
    }

    pub fn cancel_drag(&mut self) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        self.move_window(drag.start);
        true
    }
}

#[derive(Clone, Copy)]
pub struct SpectrumPlacement {
    pub work: RECT,
    pub dpi: u32,
    pub bounds: RECT,
}

impl SpectrumPlacement {
    pub fn for_monitor(monitor: HMONITOR, config: &Visualizer) -> WinResult<Self> {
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
        Ok(Self::for_config(info.rcWork, info.rcMonitor, dpi, config))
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
            work: area, dpi,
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

    pub fn at(self, left: i32, top: i32) -> RECT {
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

    pub fn position(self) -> [f32; 2] {
        let scale = 96.0 / self.dpi as f32;
        [
            (self.bounds.left - self.work.left) as f32 * scale,
            (self.bounds.top - self.work.top) as f32 * scale,
        ]
    }
}

pub struct SpectrumDrag {
    start: RECT,
    offset: POINT,
    horizontal: ResizeEdge,
    vertical: ResizeEdge,
    active: bool,
}

pub struct SpectrumLayoutChange {
    pub position: [f32; 2],
    pub size: Option<[f32; 2]>,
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
    fn bounds(&self, placement: SpectrumPlacement, delta: POINT) -> RECT {
        let start = self.start;
        let area = placement.work;
        if self.horizontal == ResizeEdge::None && self.vertical == ResizeEdge::None {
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
            start: p.bounds, offset: POINT::default(),
            horizontal: ResizeEdge::None, vertical: ResizeEdge::None, active: true,
        };
        assert_eq!(drag.bounds(p, POINT { x: 7, y: -6 }), p.bounds);
        let moved = drag.bounds(p, POINT { x: 12, y: 350 });
        assert_eq!(moved.left, p.bounds.left + 12);
        assert_eq!(moved.bottom, work.bottom);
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
            offset: POINT { x: 2, y: 2 },
            horizontal: ResizeEdge::Start,
            vertical: ResizeEdge::Start,
            active: true,
        };
        let resized = drag.bounds(placement, POINT { x: -60, y: -30 });
        assert_eq!(resized, RECT { left: -1140, top: 60, right: -480, bottom: 330 });
        let restored_config = Visualizer {
            position: Some([40.0, 40.0]),
            size: Some([440.0, 180.0]),
            ..config
        };
        assert_eq!(SpectrumPlacement::for_config(area, area, 144, &restored_config).bounds, resized);
        let clamped = drag.bounds(placement, POINT { x: i16::MAX.into(), y: -300 });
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
