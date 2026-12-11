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
    pub state: VisualizerState,
    pub window: Option<OverlayWindow>,
    pub tick: Option<Instant>,
    pub window_failed: bool,
    pub placement: Option<SpectrumPlacement>,
    pub drag: Option<SpectrumDrag>,
}

impl DesktopSpectrum {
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
            attach_to_desktop(window.hwnd(), unlocked)?;
            self.window = Some(window);
        }

        if shared_device.is_none() {
            *shared_device = Some(Device::new()?);
        }
        let device = shared_device.as_mut().unwrap();
        let window = self.window.as_mut().unwrap();
        let draw = |window: &mut OverlayWindow, device: &Device| {
            window.draw(device, |canvas, width, height| {
                draw_visualizer(canvas, width, height, &self.state, &config.visualizer, light_mode)?;
                if unlocked {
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
            return placement.at(start.left + delta.x, start.top + delta.y);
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
