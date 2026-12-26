use super::{DockBar, RevealFrame};
pub(super) use lumi_render::backdrop::Backdrop;
use lumi_render::backdrop::{self, pixels};
use windows::core::Result;
pub(super) fn sync(
    bar: &mut DockBar,
    frame: &RevealFrame,
    light: bool,
    strength: u32,
    unified_material: &str,
) -> Result<bool> {
    if frame.alpha < 0.85 {
        return Ok(false);
    }
    let dpi = bar.window.dpi();
    let shapes: Vec<_> = bar
        .layout
        .blur_shapes(unified_material)?
        .into_iter()
        .map(|shape| pixels(shape, frame.origin, frame.scale, dpi))
        .filter(|r| r[2] > r[0] && r[3] > r[1])
        .collect();
    backdrop::sync(
        &mut bar.backdrop,
        &bar.window,
        shapes,
        light,
        strength,
        bar.capture_excluded,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::{Graphics::Gdi::*, UI::WindowsAndMessaging::*};
    #[test]
    #[ignore = "短暂显示原生毛玻璃背景窗"]
    fn native_blur_region_tracks_right_dock() {
        use super::super::{DockBarConfig, DockEdge, DropQueue, HWND, primary_monitor, topology};
        let displays = topology();
        let monitor = primary_monitor(&displays).unwrap();
        let mut config = DockBarConfig {
            edge: DockEdge::Right,
            ..Default::default()
        };
        config.containers[0].pin("sample.exe".into());
        config.containers[0].real_backdrop_blur = true;
        let mut bar =
            DockBar::new(HWND::default(), &config, monitor, DropQueue::default()).unwrap();
        bar.reveal.snap(1.0);
        bar.update_window_bounds().unwrap();
        bar.show_at_layer().unwrap();
        let frame = bar.frame();
        assert!(sync(&mut bar, &frame, false, 60, "liquid_glass").unwrap());
        let layer = bar.backdrop.as_ref().unwrap();
        let hwnd = layer.window.hwnd();
        let [x, y, right, bottom, _] = layer.regions()[0];
        // SAFETY: 仅检查本测试创建的两个窗口。
        unsafe {
            let region = CreateRectRgn(0, 0, 0, 0);
            assert_ne!(GetWindowRgn(hwnd, region).0, 0);
            assert!(!PtInRegion(region, 0, 0).as_bool());
            assert!(PtInRegion(region, (x + right) / 2, (y + bottom) / 2).as_bool());
            let _ = DeleteObject(region);
            assert_eq!(GetWindow(bar.window.hwnd(), GW_HWNDNEXT).unwrap(), hwnd);
            bar.finish_exit();
            assert!(!IsWindow(hwnd).as_bool());
        }
    }
}
