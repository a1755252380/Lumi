use lumi_render::{anim::Frames, device::Device, window::OverlayWindow};
use windows::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Direct2D::{
        Common::{D2D_RECT_F, D2D1_COLOR_F},
        D2D1_ROUNDED_RECT,
    },
    UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, KillTimer, MSG, SetTimer, WM_TIMER},
};

fn main() -> windows::core::Result<()> {
    let device = Device::new()?;
    let mut window = OverlayWindow::new(
        HWND::default(),
        RECT {
            left: 80,
            top: 80,
            right: 360,
            bottom: 160,
        },
    )?;
    let mut frames = Frames::default();
    frames.animate(true);
    let timer = unsafe { SetTimer(None, 0, frames.interval().unwrap().as_millis() as u32, None) };
    if timer == 0 {
        return Err(windows::core::Error::from_win32());
    }
    let start = std::time::Instant::now();
    let mut message = MSG::default();
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        if message.message != WM_TIMER {
            unsafe { DispatchMessageW(&message) };
            continue;
        }
        let elapsed = start.elapsed().as_secs_f32();
        let width = 135.0 + 115.0 * (1.0 - (-elapsed * 8.0).exp());
        if frames.take_frame() {
            window.draw(&device, |canvas, _, _| {
                canvas.solid_round_rect(
                    D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: 8.0,
                            top: 8.0,
                            right: width,
                            bottom: 56.0,
                        },
                        radiusX: 24.0,
                        radiusY: 24.0,
                    },
                    D2D1_COLOR_F {
                        r: 0.14,
                        g: 0.24,
                        b: 0.38,
                        a: 0.85,
                    },
                )
            })?;
            window.set_visible(true);
        }
        if elapsed >= 1.0 {
            break;
        }
    }
    unsafe { KillTimer(None, timer)? };
    std::thread::sleep(std::time::Duration::from_secs(2));
    Ok(())
}
