use std::{
    cell::RefCell,
    sync::atomic::{AtomicU64, Ordering},
};

use crate::{canvas::ArtworkCache, wallpaper::DeviceWallpaperCache};

use windows::{
    Win32::{
        Foundation::HMODULE,
        Graphics::{
            Direct2D::{
                D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
                D2D1CreateFactory, ID2D1DeviceContext, ID2D1Factory1,
            },
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::{
                D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_SINGLETHREADED,
                D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
            },
            DirectComposition::{DCompositionCreateDevice, IDCompositionDevice},
            DirectWrite::{DWRITE_FACTORY_TYPE_SHARED, DWriteCreateFactory, IDWriteFactory},
            Dxgi::{
                DXGI_ERROR_DEVICE_HUNG, DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET,
                IDXGIDevice, IDXGIDevice1, IDXGIDevice3, IDXGIFactory2,
            },
        },
    },
    core::{Error, HRESULT, Interface, Result},
};

static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

pub struct Device {
    pub(crate) generation: u64,
    pub(crate) grain: RefCell<[Option<windows::Win32::Graphics::Direct2D::ID2D1Bitmap1>; 2]>,
    pub(crate) wallpaper: RefCell<Option<DeviceWallpaperCache>>,
    pub(crate) cards: RefCell<crate::widgets::CardCache>,
    pub(crate) paths: RefCell<crate::canvas::PathResources>,
    pub(crate) squircles: RefCell<crate::surface::geometry::SquircleCache>,
    pub(crate) halos: RefCell<crate::canvas::HaloCache>,
    pub(crate) artwork: RefCell<Option<ArtworkCache>>,
    pub(crate) decoded_artwork: RefCell<Option<(u64, std::sync::Arc<lumi_core::event::ArtworkBitmap>)>>,
    pub(crate) context: ID2D1DeviceContext,
    pub(crate) composition: IDCompositionDevice,
    pub(crate) write: IDWriteFactory,
    pub(crate) factory: IDXGIFactory2,
    pub(crate) d3d: ID3D11Device,
}

impl Device {
    pub fn new() -> Result<Self> {
        unsafe {
            let mut d3d = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_SINGLETHREADED | D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut d3d),
                None,
                None,
            )?;
            let d3d = d3d.ok_or_else(|| Error::from_hresult(DXGI_ERROR_DEVICE_REMOVED))?;
            let dxgi: IDXGIDevice = d3d.cast()?;
            dxgi.cast::<IDXGIDevice1>()?.SetMaximumFrameLatency(1)?;
            let factory = dxgi.GetAdapter()?.GetParent()?;
            let d2d_factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            Ok(Self {
                generation: NEXT_GENERATION.fetch_add(1, Ordering::Relaxed),
                grain: RefCell::default(),
                wallpaper: RefCell::default(),
                cards: RefCell::default(),
                paths: RefCell::default(),
                squircles: RefCell::default(),
                halos: RefCell::default(),
                artwork: RefCell::default(),
                decoded_artwork: RefCell::default(),
                context: d2d_factory
                    .CreateDevice(&dxgi)?
                    .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?,
                composition: DCompositionCreateDevice(&dxgi)?,
                write: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
                factory,
                d3d,
            })
        }
    }

    pub fn trim(&self) {
        if let Ok(dxgi) = self.d3d.cast::<IDXGIDevice3>() {
            unsafe { dxgi.Trim() };
        }
    }

    pub fn is_loss(code: HRESULT) -> bool {
        matches!(
            code,
            DXGI_ERROR_DEVICE_REMOVED | DXGI_ERROR_DEVICE_RESET | DXGI_ERROR_DEVICE_HUNG
        ) || code == HRESULT(0x8899_000C_u32 as i32)
    }

    pub fn recreate_if_lost(&mut self, code: HRESULT) -> Result<bool> {
        if Self::is_loss(code) {
            *self = Self::new()?;
            return Ok(true);
        }
        code.ok()?;
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_initialization_and_recreation() {
        let mut device = Device::new().unwrap();
        let original = device.d3d.clone();
        assert!(device.recreate_if_lost(DXGI_ERROR_DEVICE_RESET).unwrap());
        assert_ne!(device.d3d, original);
        assert!(!device.recreate_if_lost(HRESULT(0)).unwrap());
    }
}
