//! BlurBehind 作用于整个 HWND。只裁剪独立的穿透背景窗，前景保留阴影、拖动和名称提示空间。
use crate::{
    surface::{DEFAULT_SQUIRCLE_SMOOTHING, sample_squircle_polygon},
    window::OverlayWindow,
};
use windows::{
    Win32::{
        Foundation::{POINT, RECT},
        Graphics::{
            Direct2D::{Common::D2D_RECT_F, D2D1_ROUNDED_RECT},
            Gdi::*,
        },
        UI::WindowsAndMessaging::*,
    },
    core::{Error, Result},
};

pub struct Backdrop {
    pub window: OverlayWindow,
    shapes: Vec<[i32; 5]>,
    tint: Option<(bool, u32)>,
}

impl Backdrop {
    pub fn regions(&self) -> &[[i32; 5]] {
        &self.shapes
    }
}

pub fn pixels(shape: D2D1_ROUNDED_RECT, origin: [f32; 2], scale: f32, dpi: u32) -> [i32; 5] {
    let factor = dpi as f32 / 96.0;
    let px = |axis: usize, value: f32| ((origin[axis] + value * scale) * factor).round() as i32;
    let r = shape.rect;
    [
        px(0, r.left),
        px(1, r.top),
        px(0, r.right),
        px(1, r.bottom),
        (shape.radiusX * 2.0 * scale * factor).round() as i32,
    ]
}

struct Region(HRGN);
impl Drop for Region {
    fn drop(&mut self) {
        // SAFETY: 仅释放尚未交给系统的区域。
        unsafe {
            let _ = DeleteObject(self.0);
        }
    }
}

fn union(shapes: &[[i32; 5]]) -> Result<Region> {
    // SAFETY: 每次合并均检查句柄及返回值，失败时不显示未裁剪的背景。
    // 使用与前景 Direct2D 完全同源的 G2 超椭圆轮廓采样构造 `CreatePolygonRgn`，
    // 消除普通圆角矩形 `CreateRoundRectRgn` 与超椭圆之间的圆角溢边或内切。
    unsafe {
        let result = Region(CreateRectRgn(0, 0, 0, 0));
        if result.0.is_invalid() {
            return Err(Error::from_win32());
        }
        for &[x, y, right, bottom, d] in shapes {
            let bounds = D2D_RECT_F {
                left: x as f32,
                top: y as f32,
                right: right as f32,
                bottom: bottom as f32,
            };
            let radius = (d.max(0) as f32) * 0.5;
            let sampled = sample_squircle_polygon(bounds, radius, DEFAULT_SQUIRCLE_SMOOTHING, 6);
            let part = if sampled.len() >= 3 {
                let pts: Vec<POINT> = sampled
                    .into_iter()
                    .map(|[px, py]| POINT {
                        x: px.round() as i32,
                        y: py.round() as i32,
                    })
                    .collect();
                Region(CreatePolygonRgn(&pts, WINDING))
            } else {
                Region(CreateRoundRectRgn(x, y, right + 1, bottom + 1, d, d))
            };
            if part.0.is_invalid() || CombineRgn(result.0, result.0, part.0, RGN_OR).0 == 0 {
                return Err(Error::from_win32());
            }
        }
        Ok(result)
    }
}

fn tight_bounds(window_bounds: RECT, shapes: &[[i32; 5]]) -> (RECT, Vec<[i32; 5]>) {
    let min_x = shapes.iter().map(|s| s[0]).min().unwrap_or(0);
    let min_y = shapes.iter().map(|s| s[1]).min().unwrap_or(0);
    let max_x = shapes.iter().map(|s| s[2]).max().unwrap_or(0);
    let max_y = shapes.iter().map(|s| s[3]).max().unwrap_or(0);
    let rect = RECT {
        left: window_bounds.left + min_x,
        top: window_bounds.top + min_y,
        right: window_bounds.left + max_x,
        bottom: window_bounds.top + max_y,
    };
    let local = shapes
        .iter()
        .map(|&[x, y, right, bottom, d]| [x - min_x, y - min_y, right - min_x, bottom - min_y, d])
        .collect();
    (rect, local)
}

/// 将背景窗限制在前景实际需要模糊的像素区域。返回 false 或失败时调用方释放旧背景。
pub fn sync(
    layer_slot: &mut Option<Backdrop>,
    foreground: &OverlayWindow,
    shapes: Vec<[i32; 5]>,
    light: bool,
    strength: u32,
    capture_excluded: bool,
) -> Result<bool> {
    if shapes.is_empty() {
        return Ok(false);
    }
    let hwnd = foreground.hwnd();
    let mut window_bounds = RECT::default();
    // SAFETY: 两个窗口均由当前线程持有，背景窗始终紧随前景窗且不激活。
    unsafe {
        GetWindowRect(hwnd, &mut window_bounds)?;
        let (target_bounds, local_shapes) = tight_bounds(window_bounds, &shapes);
        if layer_slot.is_none() {
            let window = OverlayWindow::new_backdrop(hwnd, target_bounds)?;
            window.capture_excluded(capture_excluded)?;
            window.set_screen_hit_regions(Vec::new());
            *layer_slot = Some(Backdrop {
                window,
                shapes: Vec::new(),
                tint: None,
            });
        }
        let Some(layer) = layer_slot else {
            return Ok(false);
        };
        let target = layer.window.hwnd();
        let mut current = RECT::default();
        GetWindowRect(target, &mut current)?;
        if current != target_bounds || GetWindow(hwnd, GW_HWNDNEXT).ok() != Some(target) {
            SetWindowPos(
                target,
                hwnd,
                target_bounds.left,
                target_bounds.top,
                target_bounds.right - target_bounds.left,
                target_bounds.bottom - target_bounds.top,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            )?;
        }
        if layer.shapes != local_shapes {
            let region = union(&local_shapes)?;
            if SetWindowRgn(target, region.0, true) == 0 {
                return Err(Error::from_win32());
            }
            // SetWindowRgn 成功后系统接管 HRGN。
            std::mem::forget(region);
            layer.shapes = local_shapes;
        }
        if layer.tint != Some((light, strength)) {
            layer.window.set_backdrop_blur(true, light, strength);
            layer.tint = Some((light, strength));
        }
        layer.window.set_visible(true);
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backdrop_excludes_padding_corners_and_gaps() {
        let shape = D2D1_ROUNDED_RECT {
            rect: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                left: 0.,
                top: 0.,
                right: 80.,
                bottom: 200.,
            },
            radiusX: 20.,
            radiusY: 20.,
        };
        let first = pixels(shape, [100., 40.], 0.9, 144);
        assert_eq!(first, [150, 60, 258, 330, 54]);
        let region = union(&[first, [150, 350, 258, 450, 54]]).unwrap();
        // SAFETY: 测试期间区域由 region 持有。
        unsafe {
            for (x, y) in [(0, 0), (149, 120), (150, 60), (204, 340), (260, 100)] {
                assert!(!PtInRegion(region.0, x, y).as_bool());
            }
            assert!(PtInRegion(region.0, 204, 150).as_bool());
            assert!(PtInRegion(region.0, 204, 400).as_bool());
        }
    }

    #[test]
    fn tight_bounds_excludes_hover_and_shadow_padding() {
        let host = RECT {
            left: 1500,
            top: 200,
            right: 1920,
            bottom: 800,
        };
        let (rect, local) = tight_bounds(host, &[[340, 80, 412, 520, 48]]);
        assert_eq!(
            rect,
            RECT {
                left: 1840,
                top: 280,
                right: 1912,
                bottom: 720
            }
        );
        assert_eq!(local, vec![[0, 0, 72, 440, 48]]);
    }
}
