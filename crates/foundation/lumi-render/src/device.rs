use std::{
    cell::RefCell,
    rc::{Rc, Weak},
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

thread_local! {
    // SINGLETHREADED 设备只在创建线程复用。最后一个渲染器退出后允许驱动释放资源。
    static CURRENT_D3D: RefCell<Weak<ID3D11Device>> = const { RefCell::new(Weak::new()) };
}

pub struct Device {
    pub(crate) generation: u64,
    pub(crate) grain: RefCell<[Option<windows::Win32::Graphics::Direct2D::ID2D1Bitmap1>; 2]>,
    pub(crate) wallpaper: RefCell<Option<DeviceWallpaperCache>>,
    pub(crate) widget_shadows: RefCell<crate::surface::widget::ShadowCache>,
    pub(crate) cards: RefCell<crate::widgets::CardCache>,
    pub(crate) paths: RefCell<crate::canvas::PathResources>,
    pub(crate) swept_layouts: RefCell<std::collections::VecDeque<crate::canvas::SweptLayout>>,
    pub(crate) squircles: RefCell<crate::surface::geometry::SquircleCache>,
    pub(crate) halos: RefCell<crate::canvas::HaloCache>,
    pub(crate) artwork: RefCell<Option<ArtworkCache>>,
    pub(crate) decoded_artwork: RefCell<Option<(u64, windows::Win32::Graphics::Direct2D::ID2D1Bitmap1)>>,
    pub(crate) context: ID2D1DeviceContext,
    pub(crate) composition: IDCompositionDevice,
    pub(crate) write: IDWriteFactory,
    pub(crate) factory: IDXGIFactory2,
    pub(crate) d3d: Rc<ID3D11Device>,
}

impl Device {
    pub fn new() -> Result<Self> {
        let shared = CURRENT_D3D.with_borrow(Weak::upgrade);
        if let Some(d3d) = shared {
            // SAFETY: 仅查询本线程仍持有的设备。驱动重置或上下文创建失败时回退到新设备。
            if unsafe { d3d.GetDeviceRemovedReason() }.is_ok()
                && let Ok(device) = Self::from_d3d(d3d)
            {
                return Ok(device);
            }
        }
        Self::create_fresh()
    }

    fn create_fresh() -> Result<Self> {
        // SAFETY: 使用默认适配器，输出由 windows 绑定接管，仅在当前线程使用。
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
            let device = Self::from_d3d(Rc::new(d3d))?;
            CURRENT_D3D.with_borrow_mut(|slot| *slot = Rc::downgrade(&device.d3d));
            Ok(device)
        }
    }

    fn from_d3d(d3d: Rc<ID3D11Device>) -> Result<Self> {
        // SAFETY: 每个渲染器独立持有 D2D 上下文、合成树和缓存，避免目标、DPI 和绘制状态串用。
        unsafe {
            let dxgi: IDXGIDevice = d3d.cast()?;
            let factory = dxgi.GetAdapter()?.GetParent()?;
            let d2d_factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            Ok(Self {
                generation: NEXT_GENERATION.fetch_add(1, Ordering::Relaxed),
                grain: RefCell::default(),
                wallpaper: RefCell::default(),
                widget_shadows: RefCell::default(),
                cards: RefCell::default(),
                paths: RefCell::default(),
                swept_layouts: RefCell::default(),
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
        // Trim 影响整个底层设备，单个模块收起时避免驱逐其他可见窗口的驱动缓存。
        if Rc::strong_count(&self.d3d) > 1 {
            return;
        }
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
            // 首个报错的模块淘汰旧设备，其余模块随后可复用已经恢复的设备。
            CURRENT_D3D.with_borrow_mut(|slot| {
                if slot.ptr_eq(&Rc::downgrade(&self.d3d)) {
                    *slot = Weak::new();
                }
            });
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
    fn shared_driver_keeps_contexts_independent_and_recovers_once() -> Result<()> {
        let mut first = Device::new()?;
        let mut second = Device::new()?;
        assert!(Rc::ptr_eq(&first.d3d, &second.d3d));
        assert_ne!(first.context, second.context);
        assert_ne!(first.generation, second.generation);
        let old = Rc::downgrade(&first.d3d);
        first.recreate_if_lost(DXGI_ERROR_DEVICE_RESET)?;
        assert!(!Rc::ptr_eq(&first.d3d, &second.d3d));
        second.recreate_if_lost(DXGI_ERROR_DEVICE_RESET)?;
        assert!(Rc::ptr_eq(&first.d3d, &second.d3d));
        assert!(old.upgrade().is_none());
        drop((first, second));
        assert!(CURRENT_D3D.with_borrow(Weak::upgrade).is_none());
        Ok(())
    }

    #[test]
    fn device_initialization_and_recreation() {
        let mut device = Device::new().unwrap();
        let original = device.d3d.clone();
        assert!(device.recreate_if_lost(DXGI_ERROR_DEVICE_RESET).unwrap());
        assert_ne!(device.d3d, original);
        assert!(!device.recreate_if_lost(HRESULT(0)).unwrap());
    }
}
