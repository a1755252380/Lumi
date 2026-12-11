use std::{mem::size_of, ops::Range};

use windows::Win32::{
    Devices::Display::{
        DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
        DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
        DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME,
        DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS,
        QueryDisplayConfig,
    },
    Foundation::{BOOL, ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, HWND, LPARAM, RECT},
    Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
        MONITORINFOEXW, MonitorFromWindow,
    },
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        WindowsAndMessaging::MONITORINFOF_PRIMARY,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenEdge {
    Top,
    Bottom,
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedSeam {
    pub edge: ScreenEdge,
    /// Virtual desktop pixels along the edge, with an exclusive end.
    pub span: Range<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhysicalDisplay {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct Monitor {
    pub handle: HMONITOR,
    pub area: RECT,
    pub work: RECT,
    pub dpi: u32,
    pub primary: bool,
    pub name: String,
    pub physical_displays: Vec<PhysicalDisplay>,
    pub shared_seams: Vec<SharedSeam>,
}

impl Monitor {
    pub fn current(&self) -> Option<Self> {
        let mut monitor = monitor_info(self.handle)?;
        monitor
            .physical_displays
            .clone_from(&self.physical_displays);
        monitor.shared_seams.clone_from(&self.shared_seams);
        Some(monitor)
    }

    pub fn matches_name(&self, name: &str) -> bool {
        self.name.eq_ignore_ascii_case(name)
            || self
                .name
                .strip_prefix(r"\\.\")
                .is_some_and(|short| short.eq_ignore_ascii_case(name))
    }
}

pub fn monitor_info(handle: HMONITOR) -> Option<Monitor> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if !unsafe { GetMonitorInfoW(handle, &mut info.monitorInfo) }.as_bool() {
        return None;
    }
    Some(Monitor {
        handle,
        area: info.monitorInfo.rcMonitor,
        work: info.monitorInfo.rcWork,
        dpi: monitor_dpi(handle).unwrap_or(96),
        primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        name: wide_string(&info.szDevice),
        physical_displays: Vec::new(),
        shared_seams: Vec::new(),
    })
}

pub fn monitor_dpi(handle: HMONITOR) -> Option<u32> {
    if handle.is_invalid() {
        return None;
    }
    let (mut x, mut y) = (0, 0);
    unsafe { GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut x, &mut y) }
        .ok()
        .map(|()| x.max(1))
}

pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn collect(
        handle: HMONITOR,
        _: HDC,
        _: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        if let Some(monitor) = monitor_info(handle) {
            unsafe { &mut *(data.0 as *mut Vec<Monitor>) }.push(monitor);
        }
        true.into()
    }
    let mut monitors = Vec::new();
    let _ = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM((&raw mut monitors) as isize),
        )
    };
    monitors
        .sort_by_key(|monitor: &Monitor| (!monitor.primary, monitor.area.left, monitor.area.top));
    monitors
}

pub fn primary_monitor(monitors: &[Monitor]) -> Option<&Monitor> {
    monitors.iter().find(|monitor| monitor.primary)
}

pub fn topology() -> Vec<Monitor> {
    let mut monitors = monitors();
    let areas: Vec<_> = monitors.iter().map(|monitor| monitor.area).collect();
    for monitor in &mut monitors {
        monitor.shared_seams = shared_seams(monitor.area, &areas);
    }
    for path in active_paths() {
        if !path.targetInfo.targetAvailable.as_bool() {
            continue;
        }
        let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                adapterId: path.sourceInfo.adapterId,
                id: path.sourceInfo.id,
            },
            ..Default::default()
        };
        if unsafe { DisplayConfigGetDeviceInfo(&mut source.header) } != 0 {
            continue;
        }
        let name = wide_string(&source.viewGdiDeviceName);
        let Some(monitor) = monitors
            .iter_mut()
            .find(|monitor| monitor.matches_name(&name))
        else {
            continue;
        };
        let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
                adapterId: path.targetInfo.adapterId,
                id: path.targetInfo.id,
            },
            ..Default::default()
        };
        if unsafe { DisplayConfigGetDeviceInfo(&mut target.header) } == 0 {
            let id = wide_string(&target.monitorDevicePath);
            if !id.is_empty()
                && !monitor
                    .physical_displays
                    .iter()
                    .any(|display| display.id.eq_ignore_ascii_case(&id))
            {
                let name = wide_string(&target.monitorFriendlyDeviceName);
                monitor.physical_displays.push(PhysicalDisplay {
                    id,
                    name: if name.trim().is_empty() {
                        monitor.name.clone()
                    } else {
                        name
                    },
                });
            }
        }
    }
    for monitor in &mut monitors {
        monitor
            .physical_displays
            .sort_unstable_by(|a, b| a.id.cmp(&b.id));
    }
    monitors
}

fn active_paths() -> Vec<DISPLAYCONFIG_PATH_INFO> {
    for _ in 0..3 {
        let (mut path_count, mut mode_count) = (0, 0);
        let flags = QDC_ONLY_ACTIVE_PATHS;
        if unsafe { GetDisplayConfigBufferSizes(flags, &mut path_count, &mut mode_count) }
            != ERROR_SUCCESS
        {
            break;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        match unsafe {
            QueryDisplayConfig(
                flags,
                &mut path_count,
                paths.as_mut_ptr(),
                &mut mode_count,
                modes.as_mut_ptr(),
                None,
            )
        } {
            ERROR_SUCCESS => {
                paths.truncate(path_count as usize);
                return paths;
            }
            ERROR_INSUFFICIENT_BUFFER => continue,
            _ => break,
        }
    }
    Vec::new()
}

fn wide_string(value: &[u16]) -> String {
    let len = value
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(value.len());
    String::from_utf16_lossy(&value[..len])
}

fn shared_seams(area: RECT, areas: &[RECT]) -> Vec<SharedSeam> {
    let mut seams = Vec::new();
    for other in areas {
        let y = area.top.max(other.top)..area.bottom.min(other.bottom);
        let x = area.left.max(other.left)..area.right.min(other.right);
        for (touches, edge, span) in [
            (area.left == other.right, ScreenEdge::Left, y.clone()),
            (area.right == other.left, ScreenEdge::Right, y),
            (area.top == other.bottom, ScreenEdge::Top, x.clone()),
            (area.bottom == other.top, ScreenEdge::Bottom, x),
        ] {
            if touches && !span.is_empty() {
                seams.push(SharedSeam { edge, span });
            }
        }
    }
    seams
}

pub fn monitor_rect(monitor: HMONITOR) -> Option<RECT> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // Win32 fills a MONITORINFO of the size declared above.
    unsafe { GetMonitorInfoW(monitor, &mut info) }
        .as_bool()
        .then_some(info.rcMonitor)
}

pub fn monitor_for_window(window: HWND) -> Option<RECT> {
    monitor_rect(unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) })
}

pub fn to_pixels(dips: f32, dpi: u32) -> i32 {
    (dips * dpi as f32 / 96.0).round() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_seams_cover_only_touching_spans() {
        let main = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let side = RECT {
            left: -1280,
            top: -200,
            right: 0,
            bottom: 800,
        };
        let corner = RECT {
            left: 1920,
            top: -600,
            right: 2800,
            bottom: 0,
        };
        let above = RECT {
            left: 500,
            top: -600,
            right: 1500,
            bottom: 0,
        };
        let gap = RECT {
            left: 1921,
            ..corner
        };
        assert_eq!(
            shared_seams(main, &[main, side, corner, above, gap]),
            vec![
                SharedSeam {
                    edge: ScreenEdge::Left,
                    span: 0..800
                },
                SharedSeam {
                    edge: ScreenEdge::Top,
                    span: 500..1500
                },
            ],
        );
        assert_eq!(
            shared_seams(side, &[side, main]),
            vec![SharedSeam {
                edge: ScreenEdge::Right,
                span: 0..800
            }],
        );
    }
}
