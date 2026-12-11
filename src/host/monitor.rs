use lumi_core::display::{monitors, primary_monitor};
use windows::Win32::{
    Foundation::POINT,
    Graphics::Gdi::{HMONITOR, MONITOR_DEFAULTTONEAREST, MonitorFromPoint},
    UI::WindowsAndMessaging::GetCursorPos,
};

pub fn configured_monitor(name: &str) -> HMONITOR {
    if name.eq_ignore_ascii_case("cursor") {
        let mut cursor = POINT::default();
        if unsafe { GetCursorPos(&mut cursor) }.is_ok() {
            return unsafe { MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST) };
        }
    }
    let monitors = monitors();
    monitors.iter().find(|monitor| monitor.matches_name(name))
        .or_else(|| primary_monitor(&monitors))
        .map_or_else(HMONITOR::default, |monitor| monitor.handle)
}
