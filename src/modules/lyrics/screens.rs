use super::*;
use lumi_core::{
    avoidance::ForegroundWindow,
    display::{Monitor, monitors, topology},
};
use windows::Win32::{
    Foundation::HWND, Graphics::Gdi::HMONITOR, UI::WindowsAndMessaging::GetForegroundWindow,
};

pub(super) struct Mirror {
    pub window: OverlayWindow,
    pub engine: LyricsEngine,
    pub monitor: HMONITOR,
    pub hidden: bool,
}

impl Mirror {
    fn create(
        host: HWND,
        monitor: &Monitor,
        config: &DesktopLyrics,
        visualizer: &Visualizer,
        exclude: bool,
    ) -> windows::core::Result<Self> {
        let layout = LyricsPlacement::for_config(
            monitor.work,
            monitor.area,
            monitor.dpi,
            config,
            visualizer,
        );
        let window = if config.is_floating_layer() {
            let window = OverlayWindow::new(host, layout.bounds)?;
            window.set_topmost(true)?;
            window
        } else {
            let window = OverlayWindow::new_background(host, layout.bounds)?;
            attach_to_desktop(window.hwnd(), false)?;
            window
        };
        if exclude {
            window.capture_excluded(true)?;
        }
        Ok(Self {
            window,
            engine: LyricsEngine::new(),
            monitor: monitor.handle,
            hidden: false,
        })
    }
}

#[derive(Default)]
pub(super) struct Screens {
    pub all: Vec<Monitor>,
    pub mirrors: Vec<Mirror>,
    pub checked: Option<Instant>,
    retry_at: Option<Instant>,
    pub foreground: ForegroundWindow,
    pub foreground_at: Option<Instant>,
}

pub(super) fn identity(m: &Monitor) -> &str {
    m.physical_displays.first().map_or(&m.name, |d| &d.id)
}

pub(super) fn select<'a>(all: &'a [Monitor], display: &str) -> Option<&'a Monitor> {
    all.iter()
        .find(|m| {
            m.matches_name(display)
                || m.physical_displays
                    .iter()
                    .any(|d| d.id.eq_ignore_ascii_case(display))
        })
        .or_else(|| all.iter().find(|m| m.primary))
        .or_else(|| all.first())
}

impl DesktopLyricsModule {
    pub(super) fn refresh_screens(&mut self, now: Instant) {
        if self.drag.is_none()
            && self
                .screens
                .checked
                .is_none_or(|t| now.duration_since(t) >= Duration::from_secs(2))
        {
            let next = monitors();
            let changed = self.screens.checked.is_none()
                || next.len() != self.screens.all.len()
                || next.iter().zip(&self.screens.all).any(|(a, b)| {
                    a.handle != b.handle
                        || a.name != b.name
                        || a.primary != b.primary
                        || a.work != b.work
                        || a.area != b.area
                        || a.dpi != b.dpi
                });
            self.screens.checked = Some(now);
            if changed && !next.is_empty() {
                // 仅拓扑变化时查询物理路径。断开期间暂用主屏，配置仍指向原屏。
                self.screens.all = topology();
                self.placement = None;
                self.window_failed = false;
                self.screens.mirrors.clear();
                self.dirty = true;
            }
        }
        if self.config.pause_fullscreen
            && self
                .screens
                .foreground_at
                .is_none_or(|t| now.duration_since(t) >= Duration::from_millis(250))
        {
            // SAFETY: 只读取前台窗口句柄，分类函数接受空句柄。
            self.screens.foreground =
                lumi_core::avoidance::foreground_window(unsafe { GetForegroundWindow() });
            self.screens.foreground_at = Some(now);
        }
    }

    pub(super) fn sync_mirrors(&mut self, host: HWND, primary: HMONITOR) -> bool {
        let screens = &mut self.screens;
        if self.config.mirror
            && self.drag.is_none()
            && screens.mirrors.len() + 1 < screens.all.len()
            && screens.retry_at.is_none_or(|time| Instant::now() >= time)
        {
            screens.retry_at = None;
            for m in screens.all.iter().filter(|m| m.handle != primary) {
                if screens.mirrors.iter().any(|copy| copy.monitor == m.handle) {
                    continue;
                }
                match Mirror::create(
                    host,
                    m,
                    &self.config,
                    &self.visualizer,
                    self.exclude_from_capture,
                ) {
                    Ok(copy) => {
                        screens.mirrors.push(copy);
                        self.dirty = true;
                    }
                    Err(e) => {
                        screens.retry_at = Some(Instant::now() + Duration::from_secs(5));
                        eprintln!("歌词同步窗口创建失败 {e}");
                    }
                }
            }
        }
        let hidden =
            |monitor| self.config.pause_fullscreen && screens.foreground.fullscreen_on(monitor);
        let hide_primary = hidden(primary);
        if self.fullscreen != hide_primary {
            self.fullscreen = hide_primary;
            if hide_primary {
                if let Some(window) = &mut self.window {
                    window.set_visible(false);
                }
                self.editor.hide();
            }
            self.dirty = true;
        }
        for copy in &mut screens.mirrors {
            let hide = hidden(copy.monitor) || self.drag.is_some();
            if hide != copy.hidden {
                copy.hidden = hide;
                if hide {
                    copy.window.set_visible(false);
                }
                self.dirty = true;
            }
        }
        !hide_primary || screens.mirrors.iter().any(|m| !m.hidden)
    }
}
