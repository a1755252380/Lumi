use lumi_core::{
    config::{DesktopLyrics, Visualizer},
    display::{Monitor, to_pixels},
};
use windows::Win32::{
    Foundation::{POINT, RECT},
    Graphics::Gdi::HMONITOR,
};

const MIN_WIDTH_DIP: f32 = 400.0;
const MIN_HEIGHT_DIP: f32 = 120.0;
const SNAP_GRID_DIP: f32 = 8.0;

#[derive(Clone, Debug)]
pub struct LyricsPlacement {
    pub monitor: HMONITOR,
    pub monitor_name: String,
    pub work: RECT,
    #[allow(dead_code)]
    pub screen: RECT,
    pub dpi: u32,
    pub bounds: RECT,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResizeEdge {
    None,
    Start,
    End,
}

impl ResizeEdge {
    pub fn at(offset: i32, size: i32, grip: i32) -> Self {
        if offset < grip {
            Self::Start
        } else if offset >= size - grip {
            Self::End
        } else {
            Self::None
        }
    }

    pub fn resize(
        self,
        start: i32,
        end: i32,
        delta: i32,
        min_edge: i32,
        max_edge: i32,
        min_size: i32,
    ) -> (i32, i32) {
        match self {
            Self::Start => (
                (start + delta).clamp(min_edge, (end - min_size).max(min_edge)),
                end,
            ),
            Self::End => (
                start,
                (end + delta).clamp((start + min_size).min(max_edge), max_edge),
            ),
            Self::None => (start, end),
        }
    }
}

#[derive(Clone, Debug)]
pub struct LyricsDrag {
    pub start: RECT,
    pub start_placement: LyricsPlacement,
    pub start_size_dip: [f32; 2],
    pub grab_ratio: [f32; 2],
    pub offset: POINT,
    pub horizontal: ResizeEdge,
    pub vertical: ResizeEdge,
    pub active: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LyricsLayoutChange {
    pub position: [f32; 2],
    pub size: [f32; 2],
}

/// 按样式与层级返回默认几何尺寸（对齐计划书 §3.2 规格，逻辑 DIP）。
pub fn default_size_dip(style: &str, layer: &str) -> [f32; 2] {
    let background = layer == "background";
    match style {
        "dual" => {
            if background {
                [720.0, 132.0]
            } else {
                [620.0, 120.0]
            }
        }
        "focus" => {
            if background {
                [700.0, 132.0]
            } else {
                [580.0, 120.0]
            }
        }
        "kinetic" => {
            if background {
                [720.0, 206.0]
            } else {
                [600.0, 152.0]
            }
        }
        "editorial" => {
            if background {
                [400.0, 468.0]
            } else {
                [400.0, 420.0]
            }
        }
        "vinyl_ribbon" => {
            if background {
                [660.0, 120.0]
            } else {
                [610.0, 120.0]
            }
        }
        "cinema" => {
            if background {
                [780.0, 120.0]
            } else {
                [700.0, 120.0]
            }
        }
        // "fluid" 默认
        _ => {
            if background {
                [680.0, 380.0]
            } else {
                [520.0, 290.0]
            }
        }
    }
}

impl LyricsPlacement {
    pub fn for_monitor(
        all: &[Monitor],
        config: &DesktopLyrics,
        visualizer: &Visualizer,
    ) -> Option<Self> {
        let target = super::screens::select(all, &config.display)?;
        let mut p = Self::for_config(target.work, target.area, target.dpi, config, visualizer);
        p.monitor = target.handle;
        p.monitor_name = target.name.clone();
        Some(p)
    }

    /// 计算桌面歌词窗口物理像素矩形（严格遵循计划书 §3.4 覆盖优先级与与频谱防重叠）。
    pub fn for_config(
        work: RECT,
        screen: RECT,
        dpi: u32,
        config: &DesktopLyrics,
        visualizer: &Visualizer,
    ) -> Self {
        let area = if config.anchor == "screen_bottom" {
            screen
        } else {
            work
        };
        let area_w = (area.right - area.left).max(1);
        let area_h = (area.bottom - area.top).max(1);
        let [def_w, def_h] = default_size_dip(&config.style, &config.layer);

        // 尺寸优先级：size（仅 floating 锚点）> width_mode > style × layer 默认比例
        let raw_w = if config.is_floating_anchor()
            && let Some([w, _]) = config.size
        {
            to_pixels(w.clamp(MIN_WIDTH_DIP, 3840.0), dpi)
        } else {
            match config.width_mode.as_str() {
                "full" => area_w,
                "half" => area_w / 2,
                _ => to_pixels(def_w, dpi),
            }
        };
        let raw_h = if config.is_floating_anchor()
            && let Some([_, h]) = config.size
        {
            to_pixels(h.clamp(MIN_HEIGHT_DIP, 2160.0), dpi)
        } else {
            to_pixels(def_h, dpi)
        };
        let w = raw_w.clamp(to_pixels(MIN_WIDTH_DIP, dpi).min(area_w), area_w);
        let h = raw_h.clamp(to_pixels(MIN_HEIGHT_DIP, dpi).min(area_h), area_h);

        // 与底部桌面频谱开启时预留安全距，默认上下错位不遮挡。
        let spectrum_safe_bottom = if visualizer.enabled && visualizer.mount != "embedded_only" {
            to_pixels((visualizer.height_px * 0.55).clamp(48.0, 140.0), dpi)
        } else {
            to_pixels(28.0, dpi)
        };

        // 位置优先级：position（仅 floating 锚点）> anchor 预设锚点
        let (left, top) = if config.is_floating_anchor()
            && let Some([px, py]) = config.position
        {
            let x = area.left + to_pixels(px, dpi);
            let y = area.top + to_pixels(py, dpi);
            (
                x.clamp(area.left, area.right - w),
                y.clamp(area.top, area.bottom - h),
            )
        } else {
            let x = if config.style == "editorial" {
                area.right - w - to_pixels(36.0, dpi)
            } else {
                area.left + (area_w - w) / 2
            };
            let y = match config.anchor.as_str() {
                "above_taskbar" => area.bottom - h - spectrum_safe_bottom,
                "screen_bottom" => area.bottom - h - to_pixels(16.0, dpi),
                _ => {
                    // center / floating 无保存位置：背景态居中偏上、悬浮态留出底部频谱安全距
                    let center_y = area.top + (area_h - h) / 2;
                    let safe_max = area.bottom - h - spectrum_safe_bottom;
                    center_y.min(safe_max).max(area.top)
                }
            };
            (
                x.clamp(area.left, area.right - w),
                y.clamp(area.top, area.bottom - h),
            )
        };

        Self {
            monitor: HMONITOR::default(),
            monitor_name: String::new(),
            work: area,
            screen,
            dpi,
            bounds: RECT {
                left,
                top,
                right: left + w,
                bottom: top + h,
            },
        }
    }

    pub fn at(&self, left: i32, top: i32) -> RECT {
        let (w, h) = rect_size(self.bounds);
        RECT {
            left,
            top,
            right: left + w,
            bottom: top + h,
        }
    }

    pub fn to_dip_layout(&self) -> LyricsLayoutChange {
        let scale = 96.0 / self.dpi.max(1) as f32;
        let (w, h) = rect_size(self.bounds);
        LyricsLayoutChange {
            position: [
                (self.bounds.left - self.work.left) as f32 * scale,
                (self.bounds.top - self.work.top) as f32 * scale,
            ],
            size: [
                (w as f32 * scale).clamp(MIN_WIDTH_DIP, 3840.0),
                (h as f32 * scale).clamp(MIN_HEIGHT_DIP, 2160.0),
            ],
        }
    }
}

impl LyricsDrag {
    pub fn begin(placement: &LyricsPlacement, local_offset: POINT) -> Self {
        let (w, h) = rect_size(placement.bounds);
        let grip = to_pixels(10.0, placement.dpi).max(1);
        let scale = 96.0 / placement.dpi.max(1) as f32;
        Self {
            start: placement.bounds,
            start_placement: placement.clone(),
            start_size_dip: [w as f32 * scale, h as f32 * scale],
            grab_ratio: [
                (local_offset.x as f32 / w.max(1) as f32).clamp(0.0, 1.0),
                (local_offset.y as f32 / h.max(1) as f32).clamp(0.0, 1.0),
            ],
            offset: local_offset,
            horizontal: ResizeEdge::at(local_offset.x, w, grip),
            vertical: ResizeEdge::at(local_offset.y, h, grip),
            active: false,
        }
    }

    pub fn is_moving(&self) -> bool {
        self.horizontal == ResizeEdge::None && self.vertical == ResizeEdge::None
    }

    pub fn compute_at_cursor(
        &mut self,
        all_monitors: &[Monitor],
        cursor: POINT,
    ) -> Option<(LyricsPlacement, RECT)> {
        let delta = POINT {
            x: cursor.x - self.offset.x - self.start.left,
            y: cursor.y - self.offset.y - self.start.top,
        };
        if !self.active
            && delta.x.abs().max(delta.y.abs()) < to_pixels(3.0, self.start_placement.dpi).max(1)
        {
            return None;
        }
        self.active = true;
        if self.is_moving()
            && let Some(target) = find_monitor_for_point(all_monitors, cursor)
        {
            let area = target.work;
            let area_w = (area.right - area.left).max(1);
            let area_h = (area.bottom - area.top).max(1);
            let same = !self.start_placement.monitor_name.is_empty()
                && target.matches_name(&self.start_placement.monitor_name)
                && target.dpi == self.start_placement.dpi;
            let (w, h) = if same {
                rect_size(self.start)
            } else {
                (
                    to_pixels(self.start_size_dip[0], target.dpi).clamp(1, area_w),
                    to_pixels(self.start_size_dip[1], target.dpi).clamp(1, area_h),
                )
            };
            let raw_left = if same {
                cursor.x - self.offset.x
            } else {
                cursor.x - (w as f32 * self.grab_ratio[0]).round() as i32
            };
            let raw_top = if same {
                cursor.y - self.offset.y
            } else {
                cursor.y - (h as f32 * self.grab_ratio[1]).round() as i32
            };
            let placement = LyricsPlacement {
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
            let bounds = snap_move_rect(&placement, raw_left, raw_top);
            return Some((placement, bounds));
        }

        let p = &self.start_placement;
        let area = p.work;
        let (left, right) = self.horizontal.resize(
            self.start.left,
            self.start.right,
            delta.x,
            area.left,
            area.right,
            to_pixels(MIN_WIDTH_DIP, p.dpi).max(1),
        );
        let (top, bottom) = self.vertical.resize(
            self.start.top,
            self.start.bottom,
            delta.y,
            area.top,
            area.bottom,
            to_pixels(MIN_HEIGHT_DIP, p.dpi).max(1),
        );
        let bounds = RECT {
            left,
            top,
            right,
            bottom,
        };
        Some((p.clone(), bounds))
    }
}

/// 8px DIP 网格吸附 + 边缘/中线磁吸。
pub fn snap_move_rect(placement: &LyricsPlacement, raw_left: i32, raw_top: i32) -> RECT {
    let area = placement.work;
    let (w, h) = rect_size(placement.bounds);
    let grid = to_pixels(SNAP_GRID_DIP, placement.dpi).max(1);
    let threshold = to_pixels(8.0, placement.dpi).max(1);
    let snap_axis = |v: i32, min: i32, max: i32| {
        if let Some(target) = [min, min + (max - min) / 2, max]
            .into_iter()
            .find(|t| (v - t).abs() <= threshold)
        {
            return target;
        }
        let rel = v - min;
        let snapped = ((rel as f32 / grid as f32).round() as i32) * grid;
        (min + snapped).clamp(min, max.max(min))
    };
    placement.at(
        snap_axis(raw_left, area.left, area.right - w),
        snap_axis(raw_top, area.top, area.bottom - h),
    )
}

pub fn rect_size(rect: RECT) -> (i32, i32) {
    (
        (rect.right - rect.left).max(0),
        (rect.bottom - rect.top).max(0),
    )
}

fn find_monitor_for_point(all_monitors: &[Monitor], pt: POINT) -> Option<&Monitor> {
    if let Some(m) = all_monitors.iter().find(|m| {
        pt.x >= m.area.left && pt.x < m.area.right && pt.y >= m.area.top && pt.y < m.area.bottom
    }) {
        return Some(m);
    }
    all_monitors.iter().min_by_key(|m| {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_size_and_override_priority() {
        let screen = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let work = RECT {
            bottom: 1040,
            ..screen
        };
        let vis = Visualizer::default();
        let mut cfg = DesktopLyrics {
            style: "dual".into(),
            layer: "floating".into(),
            ..Default::default()
        };
        let p = LyricsPlacement::for_config(work, screen, 96, &cfg, &vis);
        assert_eq!(rect_size(p.bounds), (620, 120));

        // 预设锚点忽略 size/position
        cfg.anchor = "center".into();
        cfg.size = Some([450.0, 140.0]);
        cfg.position = Some([20.0, 20.0]);
        let p_center = LyricsPlacement::for_config(work, screen, 96, &cfg, &vis);
        assert_eq!(rect_size(p_center.bounds), (620, 120));

        // floating 锚点下 size > width_mode > 默认
        cfg.anchor = "floating".into();
        cfg.width_mode = "full".into();
        let p_float = LyricsPlacement::for_config(work, screen, 96, &cfg, &vis);
        assert_eq!(rect_size(p_float.bounds), (450, 140));
        assert_eq!((p_float.bounds.left, p_float.bounds.top), (20, 20));

        // 小于最小尺寸的旧配置自动钳制到 400 × 120
        cfg.size = Some([260.0, 80.0]);
        let p_clamped = LyricsPlacement::for_config(work, screen, 96, &cfg, &vis);
        assert_eq!(rect_size(p_clamped.bounds), (400, 120));
    }

    #[test]
    fn snap_and_spectrum_clearance() {
        let screen = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let work = RECT {
            bottom: 1040,
            ..screen
        };
        let mut vis = Visualizer {
            enabled: true,
            ..Default::default()
        };
        let cfg = DesktopLyrics {
            anchor: "above_taskbar".into(),
            style: "focus".into(),
            ..Default::default()
        };
        let with_spec = LyricsPlacement::for_config(work, screen, 96, &cfg, &vis);
        vis.enabled = false;
        let without_spec = LyricsPlacement::for_config(work, screen, 96, &cfg, &vis);
        assert!(with_spec.bounds.bottom < without_spec.bounds.bottom);

        let snapped = snap_move_rect(&with_spec, 13, 19);
        assert_eq!(snapped.left % 8, 0);
        assert_eq!(snapped.top % 8, 0);
    }

    #[test]
    fn cross_screen_drag_scales_to_target_dpi() {
        let m1 = Monitor {
            handle: HMONITOR(1 as _),
            area: RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            work: RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            },
            dpi: 96,
            primary: true,
            name: r"\\.\DISPLAY1".into(),
            physical_displays: Vec::new(),
            shared_seams: Vec::new(),
        };
        let mut m2 = Monitor {
            handle: HMONITOR(2 as _),
            area: RECT {
                left: 1920,
                top: 0,
                right: 3840,
                bottom: 1080,
            },
            work: RECT {
                left: 1920,
                top: 0,
                right: 3840,
                bottom: 1040,
            },
            dpi: 144,
            primary: false,
            name: r"\\.\DISPLAY2".into(),
            physical_displays: Vec::new(),
            shared_seams: Vec::new(),
        };
        let cfg = DesktopLyrics {
            style: "focus".into(),
            anchor: "floating".into(),
            ..Default::default()
        };
        m2.physical_displays
            .push(lumi_core::display::PhysicalDisplay {
                id: "panel-2".into(),
                name: "secondary".into(),
            });
        let saved = DesktopLyrics {
            display: "panel-2".into(),
            ..cfg.clone()
        };
        let restored = |all: &[Monitor]| {
            LyricsPlacement::for_monitor(all, &saved, &Visualizer::default()).unwrap()
        };
        assert_eq!(restored(std::slice::from_ref(&m1)).monitor, m1.handle);
        assert_eq!(restored(&[m1.clone(), m2.clone()]).monitor, m2.handle);
        let mut p = LyricsPlacement::for_config(m1.work, m1.area, m1.dpi, &cfg, &Visualizer::default());
        p.monitor = m1.handle;
        p.monitor_name = m1.name.clone();
        let mut drag = LyricsDrag::begin(&p, POINT { x: 290, y: 50 });
        let (target_p, bounds) = drag
            .compute_at_cursor(&[m1, m2], POINT { x: 2800, y: 400 })
            .unwrap();
        assert_eq!(target_p.dpi, 144);
        assert_eq!(rect_size(bounds), (870, 180));
    }

    #[test]
    fn all_seven_styles_default_sizes_and_spectrum_clearance() {
        let screen = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let work = RECT {
            bottom: 1040,
            ..screen
        };
        let vis_on = Visualizer {
            enabled: true,
            height_px: 120.0,
            mount: "desktop".into(),
            ..Default::default()
        };
        let vis_off = Visualizer {
            enabled: false,
            ..vis_on.clone()
        };

        let cases = [
            ("dual", "floating", (620, 120)),
            ("dual", "background", (720, 132)),
            ("focus", "floating", (580, 120)),
            ("focus", "background", (700, 132)),
            ("fluid", "floating", (520, 290)),
            ("fluid", "background", (680, 380)),
            ("kinetic", "floating", (600, 152)),
            ("kinetic", "background", (720, 206)),
            ("editorial", "floating", (400, 420)),
            ("editorial", "background", (400, 468)),
            ("vinyl_ribbon", "floating", (610, 120)),
            ("vinyl_ribbon", "background", (660, 120)),
            ("cinema", "floating", (700, 120)),
            ("cinema", "background", (780, 120)),
        ];

        for (style, layer, expected_size) in cases {
            let cfg = DesktopLyrics {
                style: style.into(),
                layer: layer.into(),
                anchor: "above_taskbar".into(),
                ..Default::default()
            };
            let with_spec = LyricsPlacement::for_config(work, screen, 96, &cfg, &vis_on);
            let without_spec = LyricsPlacement::for_config(work, screen, 96, &cfg, &vis_off);
            assert_eq!(
                rect_size(with_spec.bounds),
                expected_size,
                "unexpected size for {style}/{layer}"
            );
            assert!(
                with_spec.bounds.bottom < without_spec.bounds.bottom,
                "spectrum clearance missing for {style}/{layer}"
            );
            assert!(with_spec.bounds.left >= work.left && with_spec.bounds.right <= work.right);
            assert!(with_spec.bounds.top >= work.top && with_spec.bounds.bottom <= work.bottom);
            if style == "editorial" {
                assert_eq!(with_spec.bounds.right, work.right - 36);
            }
        }
    }
}
