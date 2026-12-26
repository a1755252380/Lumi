use crate::{canvas::Canvas, device::Device};
use windows::{
    Win32::Graphics::{
        Direct2D::{Common::*, *},
        Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
    },
    core::Result,
};

/// Transparent Direct2D surface with a staging bitmap for premultiplied RGBA readback.
pub struct OffscreenSurface {
    device: Device,
    target: ID2D1Bitmap1,
    staging: ID2D1Bitmap1,
    size: D2D_SIZE_U,
}

impl OffscreenSurface {
    pub fn new(width: u32, height: u32) -> Result<Self> {
        let device = Device::new()?;
        let size = D2D_SIZE_U { width, height };
        let bitmap = |options| unsafe {
            device.context.CreateBitmap(
                size,
                None,
                0,
                &D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    bitmapOptions: options,
                    ..Default::default()
                },
            )
        };
        let target = bitmap(D2D1_BITMAP_OPTIONS_TARGET)?;
        let staging = bitmap(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW)?;
        Ok(Self {
            device,
            target,
            staging,
            size,
        })
    }

    pub fn draw_rgba(
        &self,
        dpi: u32,
        pixels: &mut [u8],
        draw: impl FnOnce(&Canvas) -> Result<()>,
    ) -> Result<()> {
        let stride = self.size.width as usize * 4;
        assert_eq!(pixels.len(), stride * self.size.height as usize);
        let context = &self.device.context;
        unsafe {
            context.SetDpi(dpi as f32, dpi as f32);
            context.SetTarget(&self.target);
            context.BeginDraw();
            context.Clear(None);
            let drawn = draw(&Canvas::new(&self.device));
            let ended = context.EndDraw(None, None);
            context.SetTarget(None::<&ID2D1Image>);
            drawn.and(ended)?;
            self.staging.CopyFromBitmap(None, &self.target, None)?;
            let mapped = self.staging.Map(D2D1_MAP_OPTIONS_READ)?;
            for (row, output) in pixels.chunks_exact_mut(stride).enumerate() {
                let input = std::slice::from_raw_parts(
                    mapped.bits.add(row * mapped.pitch as usize),
                    stride,
                );
                for (bgra, rgba) in input
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(output.as_chunks_mut::<4>().0)
                {
                    rgba.copy_from_slice(&[bgra[2], bgra[1], bgra[0], bgra[3]]);
                }
            }
            self.staging.Unmap()
        }
    }
}
