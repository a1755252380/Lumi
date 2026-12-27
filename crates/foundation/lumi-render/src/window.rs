use std::cell::{Cell, RefCell};

use windows::{
    Win32::{
        Foundation::{BOOL, ERROR_CLASS_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Direct2D::{
                Common::{D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT},
                D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET,
                D2D1_BITMAP_PROPERTIES1, ID2D1Bitmap1, ID2D1Image,
            },
            DirectComposition::{IDCompositionDevice, IDCompositionTarget, IDCompositionVisual},
            Dwm::DwmExtendFrameIntoClientArea,
            Dxgi::{
                Common::{
                    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN,
                    DXGI_SAMPLE_DESC,
                },
                DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG,
                DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGISurface,
                IDXGISwapChain1,
            },
            Gdi::{
                BLACK_BRUSH, DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, FillRect,
                GetMonitorInfoW, GetStockObject, HBRUSH, HDC, HMONITOR, MONITORINFOEXW, PtInRect,
                ScreenToClient,
            },
        },
        System::LibraryLoader::{GetModuleHandleW, GetProcAddress},
        UI::{
            Controls::MARGINS,
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{
                GetCapture, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{Error, PCWSTR, Result, s, w},
};

use crate::{canvas::Canvas, device::Device};

const WM_MOUSELEAVE: u32 = 0x02A3;

pub const OVERLAY_DPI_CHANGED: u32 = WM_APP + 22;
pub const OVERLAY_MOUSE_PRESS: u32 = WM_APP + 23;
pub const OVERLAY_MOUSE_CLICK: u32 = WM_APP + 24;
pub const OVERLAY_MOUSE_MOVE: u32 = WM_APP + 25;
pub const OVERLAY_MOUSE_LEAVE: u32 = WM_APP + 26;
pub const OVERLAY_MOUSE_WHEEL: u32 = WM_APP + 27;
pub const OVERLAY_CAPTURE_LOST: u32 = WM_APP + 28;
pub const OVERLAY_MOUSE_RCLICK: u32 = WM_APP + 29;
pub const OVERLAY_MOUSE_HWHEEL: u32 = WM_APP + 190;

/// Decodes signed client pixel coordinates forwarded by the overlay window.
pub fn overlay_point(value: LPARAM) -> POINT {
    POINT {
        x: i32::from(value.0 as i16),
        y: i32::from((value.0 >> 16) as i16),
    }
}

fn pack_point(point: POINT) -> LPARAM {
    LPARAM(((point.x as u16 as u32) | ((point.y as u16 as u32) << 16)) as isize)
}

/// Returns the monitor's current display refresh rate within the supported range.
pub fn monitor_refresh_hz(monitor: HMONITOR) -> u32 {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    unsafe {
        if GetMonitorInfoW(monitor, &mut info.monitorInfo).as_bool()
            && EnumDisplaySettingsW(
                PCWSTR(info.szDevice.as_ptr()),
                ENUM_CURRENT_SETTINGS,
                &mut mode,
            )
            .as_bool()
        {
            mode.dmDisplayFrequency.clamp(60, 240)
        } else {
            60
        }
    }
}

pub struct OverlayWindow {
    hwnd: HWND,
    input: Box<WindowInput>,
    surface: Option<Surface>,
    visible: bool,
    background: bool,
}

/// 覆盖窗口悬停/拖拽游标形态。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverlayCursor {
    #[default]
    Arrow,
    Move,
    SizeWe,
    SizeNs,
    SizeNwse,
    SizeNesw,
    Hand,
}

impl OverlayCursor {
    fn idc(self) -> PCWSTR {
        match self {
            Self::Arrow => IDC_ARROW,
            Self::Move => IDC_SIZEALL,
            Self::SizeWe => IDC_SIZEWE,
            Self::SizeNs => IDC_SIZENS,
            Self::SizeNwse => IDC_SIZENWSE,
            Self::SizeNesw => IDC_SIZENESW,
            Self::Hand => IDC_HAND,
        }
    }

    fn apply(self) {
        unsafe {
            if let Ok(handle) = LoadCursorW(None, self.idc()) {
                SetCursor(handle);
            }
        }
    }
}

struct WindowInput {
    events: HWND,
    screen_hit_bounds: RefCell<Option<Vec<RECT>>>,
    cursor: Cell<OverlayCursor>,
    clear_black: bool,
    background: bool,
}

struct Surface {
    target: IDCompositionTarget,
    visual: IDCompositionVisual,
    composition: IDCompositionDevice,
    bitmap: Option<ID2D1Bitmap1>,
    swap: IDXGISwapChain1,
    size: (u32, u32),
    dpi: u32,
}

impl OverlayWindow {
    pub fn new(events: HWND, bounds: RECT) -> Result<Self> {
        Self::create(events, bounds, WS_EX_LAYERED | WS_EX_TRANSPARENT, false, false)
    }

    pub fn new_interactive(events: HWND, bounds: RECT) -> Result<Self> {
        Self::create(events, bounds, WINDOW_EX_STYLE(0), false, false)
    }

    pub fn new_interactive_desktop(events: HWND, bounds: RECT) -> Result<Self> {
        Self::create(events, bounds, WINDOW_EX_STYLE(0), true, false)
    }

    pub fn new_background(events: HWND, bounds: RECT) -> Result<Self> {
        Self::create(events, bounds, WS_EX_LAYERED | WS_EX_TRANSPARENT, true, false)
    }

    /// 创建专用于系统级背景毛玻璃的穿透窗口。
    /// 不启用 WS_EX_NOREDIRECTIONBITMAP（使 SetWindowRgn 精确裁剪圆角/多胶囊区域），
    /// 也不启用 WS_EX_LAYERED（避免 LWA_ALPHA 与 DwmExtendFrameIntoClientArea / BlurBehind 冲突导致白底）。
    pub fn new_backdrop(events: HWND, bounds: RECT) -> Result<Self> {
        let window = Self::create(events, bounds, WS_EX_TRANSPARENT, true, true)?;
        let margins = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        // SAFETY: 窗口已在本线程创建，扩展 DWM 玻璃帧并配合 BLACK_BRUSH 使 GDI 表面保持全透明。
        let _ = unsafe { DwmExtendFrameIntoClientArea(window.hwnd, &margins) };
        Ok(window)
    }

    fn create(
        events: HWND,
        bounds: RECT,
        input_style: WINDOW_EX_STYLE,
        background: bool,
        with_redirection: bool,
    ) -> Result<Self> {
        let instance = unsafe { GetModuleHandleW(None)? }.into();
        let class = if background {
            w!("Lumi.Visualizer")
        } else {
            w!("Lumi.Overlay")
        };
        let z_style = if background {
            WINDOW_EX_STYLE(0)
        } else {
            WS_EX_TOPMOST
        };
        let atom = unsafe {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                lpszClassName: class,
                ..Default::default()
            })
        };
        if atom == 0 {
            let error = Error::from_win32();
            if error.code() != ERROR_CLASS_ALREADY_EXISTS.to_hresult() {
                return Err(error);
            }
        }
        let input = Box::new(WindowInput {
            events,
            screen_hit_bounds: RefCell::new(None),
            cursor: Cell::new(OverlayCursor::Arrow),
            clear_black: with_redirection,
            background,
        });
        let redirection_style = if with_redirection {
            WINDOW_EX_STYLE(0)
        } else {
            WS_EX_NOREDIRECTIONBITMAP
        };
        let hwnd = unsafe {
            CreateWindowExW(
                z_style
                    | redirection_style
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | input_style,
                class,
                w!("Lumi"),
                WS_POPUP,
                bounds.left,
                bounds.top,
                bounds.right - bounds.left,
                bounds.bottom - bounds.top,
                None,
                None,
                instance,
                Some((&raw const *input).cast()),
            )?
        };
        Ok(Self {
            hwnd,
            input,
            surface: None,
            visible: false,
            background,
        })
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn set_mouse_passthrough(&self, enabled: bool) -> Result<()> {
        unsafe {
            let current = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            let passthrough = (WS_EX_LAYERED | WS_EX_TRANSPARENT).0 as isize;
            let style = if enabled {
                current | passthrough
            } else {
                current & !passthrough
            };
            if style != current && SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, style) == 0 {
                return Err(Error::from_win32());
            }
        }
        Ok(())
    }

    pub fn set_screen_hit_bounds(&self, bounds: RECT) {
        self.set_screen_hit_regions(vec![bounds]);
    }

    /// 仅接收命中任意可交互区域的鼠标事件，保留区域之间的穿透。
    pub fn set_screen_hit_regions(&self, regions: Vec<RECT>) {
        self.input.screen_hit_bounds.replace(Some(regions));
    }

    /// 设置当前覆盖窗口鼠标游标形态，并立即刷新系统光标。
    pub fn set_cursor(&self, cursor: OverlayCursor) {
        if self.input.cursor.replace(cursor) != cursor {
            cursor.apply();
        }
    }

    pub fn dpi(&self) -> u32 {
        match unsafe { GetDpiForWindow(self.hwnd) } {
            0 => 96,
            dpi => dpi,
        }
    }

    pub fn client_size_dips(&self) -> Result<(f32, f32)> {
        let mut rect = RECT::default();
        unsafe { GetClientRect(self.hwnd, &mut rect)? };
        let scale = 96.0 / self.dpi() as f32;
        Ok((rect.right as f32 * scale, rect.bottom as f32 * scale))
    }

    pub fn set_bounds(&mut self, bounds: RECT) -> Result<()> {
        let mut current = RECT::default();
        unsafe { GetWindowRect(self.hwnd, &mut current)? };
        if current != bounds {
            position_window(self.hwnd, bounds)?;
        }
        Ok(())
    }

    pub fn set_topmost(&self, topmost: bool) -> Result<()> {
        unsafe {
            SetWindowPos(
                self.hwnd,
                if topmost { HWND_TOPMOST } else { HWND_BOTTOM },
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            )
        }
    }

    pub fn capture_excluded(&self, excluded: bool) -> Result<()> {
        let affinity = if excluded {
            WDA_EXCLUDEFROMCAPTURE
        } else {
            WDA_NONE
        };
        if let Err(error) = unsafe { SetWindowDisplayAffinity(self.hwnd, affinity) } {
            eprintln!("Unable to update overlay display affinity: {error}");
        }
        Ok(())
    }

    /// 启用或关闭 Windows 合成器级实时背景毛玻璃（BlurBehind）。
    /// 使用 ACCENT_ENABLE_BLURBEHIND（而非 Acrylic），在 Windows 11 下可严格遵守 SetWindowRgn 圆角裁剪，
    /// 且不叠加 DWM 白底着色；材质明暗与折射高光统一由前景 DirectComposition 层精确绘制。
    /// 关闭时恢复为 ACCENT_DISABLED，不产生额外合成开销。
    pub fn set_backdrop_blur(&self, enabled: bool, _light: bool, _strength: u32) {
        #[repr(C)]
        struct AccentPolicy {
            accent_state: u32,
            accent_flags: u32,
            gradient_color: u32,
            animation_id: u32,
        }
        #[repr(C)]
        struct WindowCompositionAttribData {
            attrib: u32,
            pv_data: *mut AccentPolicy,
            cb_data: usize,
        }
        type SetWcaFn = unsafe extern "system" fn(HWND, *mut WindowCompositionAttribData) -> BOOL;

        const WCA_ACCENT_POLICY: u32 = 19;
        const ACCENT_DISABLED: u32 = 0;
        const ACCENT_ENABLE_BLURBEHIND: u32 = 3;

        let mut policy = if enabled {
            AccentPolicy {
                accent_state: ACCENT_ENABLE_BLURBEHIND,
                accent_flags: 0,
                gradient_color: 0,
                animation_id: 0,
            }
        } else {
            AccentPolicy {
                accent_state: ACCENT_DISABLED,
                accent_flags: 0,
                gradient_color: 0,
                animation_id: 0,
            }
        };
        let mut data = WindowCompositionAttribData {
            attrib: WCA_ACCENT_POLICY,
            pv_data: &mut policy,
            cb_data: size_of::<AccentPolicy>(),
        };

        unsafe {
            if let Ok(user32) = GetModuleHandleW(w!("user32.dll"))
                && let Some(proc) = GetProcAddress(user32, s!("SetWindowCompositionAttribute"))
            {
                let func: SetWcaFn = std::mem::transmute(proc);
                let _ = func(self.hwnd, &mut data);
            }
        }
    }

    pub fn set_visible(&mut self, visible: bool) {
        if self.visible != visible {
            unsafe {
                if visible && self.background {
                    // The caller selects the z-order when configuring the desktop layer.
                    let _ = SetWindowPos(
                        self.hwnd,
                        None,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOACTIVATE
                            | SWP_NOOWNERZORDER
                            | SWP_NOMOVE
                            | SWP_NOSIZE
                            | SWP_NOZORDER
                            | SWP_SHOWWINDOW,
                    );
                } else {
                    let _ =
                        ShowWindow(self.hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
                }
            }
            self.visible = visible;
        }
        if !visible {
            self.release_surface();
        }
    }

    pub fn release_surface(&mut self) {
        self.surface = None;
    }

    pub fn draw(
        &mut self,
        device: &Device,
        draw: impl FnOnce(&Canvas, f32, f32) -> Result<()>,
    ) -> Result<()> {
        let mut rect = RECT::default();
        unsafe { GetClientRect(self.hwnd, &mut rect)? };
        let size = (
            (rect.right - rect.left).max(1) as u32,
            (rect.bottom - rect.top).max(1) as u32,
        );
        let dpi = self.dpi();
        if self
            .surface
            .as_ref()
            .is_some_and(|surface| surface.composition != device.composition)
        {
            self.release_surface();
        }
        let mut needs_commit = false;
        let surface = match &mut self.surface {
            Some(surface) => {
                if surface.size != size {
                    needs_commit = true;
                }
                surface.resize(device, size, dpi)?;
                surface
            }
            surface @ None => {
                needs_commit = true;
                surface.insert(Surface::new(device, self.hwnd, size, dpi)?)
            }
        };
        render_to_swap_chain(
            device,
            &surface.swap,
            surface.bitmap.as_ref().unwrap(),
            size,
            dpi,
            draw,
        )?;
        // 交换链已绑定至 DirectComposition Visual 且尺寸未变时，Present 即可通知 DWM 更新，
        // 避免每帧额外的同步 Commit 开销。
        if needs_commit {
            unsafe { device.composition.Commit()? };
        }
        Ok(())
    }

    /// Renders into a fresh swap chain before repositioning when the overlay size
    /// changes, so `SetWindowPos` and `IDCompositionDevice::Commit` happen back
    /// to back without exposing an intermediate stretched or shifted frame.
    pub fn draw_in_bounds(
        &mut self,
        bounds: RECT,
        dpi: u32,
        device: &Device,
        draw: impl FnOnce(&Canvas, f32, f32) -> Result<()>,
    ) -> Result<()> {
        let mut current = RECT::default();
        unsafe { GetWindowRect(self.hwnd, &mut current)? };
        let size = (
            (bounds.right - bounds.left).max(1) as u32,
            (bounds.bottom - bounds.top).max(1) as u32,
        );
        let bounds_changed = current != bounds;
        if self
            .surface
            .as_ref()
            .is_some_and(|surface| surface.composition != device.composition)
        {
            self.release_surface();
        }
        if bounds_changed
            && let Some(surface) = &mut self.surface
            && surface.size != size
        {
            let new_swap = Surface::create_swap_chain(device, size)?;
            let new_bitmap = Surface::target_bitmap(device, &new_swap, dpi)?;
            render_to_swap_chain(device, &new_swap, &new_bitmap, size, dpi, draw)?;
            position_window(self.hwnd, bounds)?;
            unsafe {
                surface.visual.SetContent(&new_swap)?;
                device.composition.Commit()?;
            }
            surface.swap = new_swap;
            surface.bitmap = Some(new_bitmap);
            surface.size = size;
            surface.dpi = dpi;
            return Ok(());
        }
        if bounds_changed {
            position_window(self.hwnd, bounds)?;
        }
        self.draw(device, draw)
    }
}

fn render_to_swap_chain(
    device: &Device,
    swap: &IDXGISwapChain1,
    bitmap: &ID2D1Bitmap1,
    size: (u32, u32),
    dpi: u32,
    draw: impl FnOnce(&Canvas, f32, f32) -> Result<()>,
) -> Result<()> {
    let context = &device.context;
    let scale = 96.0 / dpi as f32;
    unsafe {
        context.SetDpi(dpi as f32, dpi as f32);
        context.SetTarget(bitmap);
        context.BeginDraw();
        context.Clear(None);
        let result = draw(
            &Canvas::new(device),
            size.0 as f32 * scale,
            size.1 as f32 * scale,
        );
        let end = context.EndDraw(None, None);
        context.SetTarget(None::<&ID2D1Image>);
        result?;
        end?;
        swap.Present(0, DXGI_PRESENT(0)).ok()
    }
}

impl Drop for OverlayWindow {
    fn drop(&mut self) {
        self.release_surface();
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

impl Surface {
    fn create_swap_chain(device: &Device, size: (u32, u32)) -> Result<IDXGISwapChain1> {
        unsafe {
            device.factory.CreateSwapChainForComposition(
                device.d3d.as_ref(),
                &DXGI_SWAP_CHAIN_DESC1 {
                    Width: size.0,
                    Height: size.1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 2,
                    Scaling: DXGI_SCALING_STRETCH,
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                    AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                    ..Default::default()
                },
                None,
            )
        }
    }

    fn new(device: &Device, hwnd: HWND, size: (u32, u32), dpi: u32) -> Result<Self> {
        unsafe {
            let swap = Self::create_swap_chain(device, size)?;
            let bitmap = Self::target_bitmap(device, &swap, dpi)?;
            let composition = device.composition.clone();
            let target = composition.CreateTargetForHwnd(hwnd, true)?;
            let visual = composition.CreateVisual()?;
            visual.SetContent(&swap)?;
            target.SetRoot(&visual)?;
            Ok(Self {
                target,
                visual,
                composition,
                bitmap: Some(bitmap),
                swap,
                size,
                dpi,
            })
        }
    }

    fn resize(&mut self, device: &Device, size: (u32, u32), dpi: u32) -> Result<()> {
        if self.size != size {
            // The shared context has already detached its target at the end of draw.
            self.bitmap = None;
            unsafe {
                self.swap.ResizeBuffers(
                    0,
                    size.0,
                    size.1,
                    DXGI_FORMAT_UNKNOWN,
                    DXGI_SWAP_CHAIN_FLAG(0),
                )?;
            }
            self.size = size;
        }
        if self.dpi != dpi || self.bitmap.is_none() {
            self.bitmap = Some(Self::target_bitmap(device, &self.swap, dpi)?);
            self.dpi = dpi;
        }
        Ok(())
    }

    fn target_bitmap(device: &Device, swap: &IDXGISwapChain1, dpi: u32) -> Result<ID2D1Bitmap1> {
        unsafe {
            let buffer: IDXGISurface = swap.GetBuffer(0)?;
            device.context.CreateBitmapFromDxgiSurface(
                &buffer,
                Some(&D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: dpi as f32,
                    dpiY: dpi as f32,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                    ..Default::default()
                }),
            )
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // Remove the compositor's reference to the content even when the HWND stays alive.
        unsafe {
            if self.target.SetRoot(None::<&IDCompositionVisual>).is_ok() {
                let _ = self.composition.Commit();
            }
        }
    }
}

fn position_window(hwnd: HWND, rect: RECT) -> Result<()> {
    unsafe {
        SetWindowPos(
            hwnd,
            None,
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
            SWP_NOACTIVATE | SWP_NOZORDER,
        )
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        let input = (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const WindowInput).as_ref();
        let events = input.map_or(HWND::default(), |input| input.events);
        match msg {
            WM_NCCREATE => {
                let create = &*(lparam.0 as *const CREATESTRUCTW);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
            }
            WM_DPICHANGED => {
                // The owner repositions child overlays using the parent client space.
                if GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & WS_CHILD.0 == 0 {
                    let _ = position_window(hwnd, *(lparam.0 as *const RECT));
                }
                if !events.is_invalid() {
                    let _ = PostMessageW(
                        events,
                        OVERLAY_DPI_CHANGED,
                        WPARAM(hwnd.0 as usize),
                        LPARAM(0),
                    );
                }
                return LRESULT(0);
            }
            WM_WINDOWPOSCHANGING => {
                // 桌面背景层非置顶窗口严禁被系统擅自提到 HWND_TOP / HWND_NOTOPMOST，
                // 避免打开文件夹或切换前景应用时瞬间穿透到其他软件最上层并闪白框。
                if input.is_some_and(|i| i.background) {
                    let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
                    if ex & WS_EX_TOPMOST.0 == 0 {
                        let wp = &mut *(lparam.0 as *mut WINDOWPOS);
                        if (wp.flags.0 & SWP_NOZORDER.0) == 0
                            && (wp.hwndInsertAfter == HWND_TOP
                                || wp.hwndInsertAfter == HWND_NOTOPMOST)
                        {
                            wp.flags |= SWP_NOZORDER;
                        }
                    }
                }
            }
            WM_CAPTURECHANGED => {
                if !events.is_invalid() {
                    let _ = PostMessageW(
                        events,
                        OVERLAY_CAPTURE_LOST,
                        WPARAM(hwnd.0 as usize),
                        LPARAM(0),
                    );
                }
                return LRESULT(0);
            }
            WM_SETCURSOR => {
                if (lparam.0 & 0xffff) as u32 == HTCLIENT {
                    if let Some(input) = input {
                        input.cursor.get().apply();
                    } else {
                        OverlayCursor::Arrow.apply();
                    }
                    return LRESULT(1);
                }
            }
            WM_NCHITTEST | WM_MOUSEACTIVATE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONUP
            | WM_MOUSEMOVE | WM_MOUSELEAVE | WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
                let interactive = style & WS_EX_TRANSPARENT.0 == 0;
                if msg == WM_NCHITTEST {
                    let point = overlay_point(lparam);
                    let within_bounds = input.is_none_or(|input| {
                        input
                            .screen_hit_bounds
                            .borrow()
                            .as_ref()
                            .is_none_or(|regions| {
                                regions
                                    .iter()
                                    .any(|bounds| PtInRect(bounds, point).as_bool())
                            })
                    });
                    return LRESULT(if interactive && within_bounds {
                        HTCLIENT as isize
                    } else {
                        HTTRANSPARENT as isize
                    });
                }
                if interactive {
                    if msg == WM_MOUSEACTIVATE {
                        return LRESULT(MA_NOACTIVATE as isize);
                    }
                    if !events.is_invalid() {
                        let source = WPARAM(hwnd.0 as usize);
                        let (message, value, point) = match msg {
                            WM_LBUTTONDOWN => (OVERLAY_MOUSE_PRESS, source, lparam),
                            WM_LBUTTONUP => (OVERLAY_MOUSE_CLICK, source, lparam),
                            WM_RBUTTONUP => (OVERLAY_MOUSE_RCLICK, source, lparam),
                            WM_MOUSELEAVE => (OVERLAY_MOUSE_LEAVE, source, LPARAM(0)),
                            WM_MOUSEMOVE => {
                                let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                                    dwFlags: TME_LEAVE,
                                    hwndTrack: hwnd,
                                    dwHoverTime: 0,
                                });
                                (OVERLAY_MOUSE_MOVE, source, lparam)
                            }
                            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                                let mut point = overlay_point(lparam);
                                if !ScreenToClient(hwnd, &mut point).as_bool() {
                                    return LRESULT(0);
                                }
                                let delta = ((wparam.0 >> 16) as i16) as isize;
                                let out_msg = if msg == WM_MOUSEHWHEEL {
                                    OVERLAY_MOUSE_HWHEEL
                                } else {
                                    OVERLAY_MOUSE_WHEEL
                                };
                                (out_msg, WPARAM(delta as usize), pack_point(point))
                            }
                            _ => unreachable!(),
                        };
                        if msg == WM_LBUTTONDOWN {
                            SetCapture(hwnd);
                        }
                        let _ = PostMessageW(events, message, value, point);
                    }
                }
                // Queue button-up before releasing capture, which sends WM_CAPTURECHANGED.
                if msg == WM_LBUTTONUP && GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
                if interactive {
                    return LRESULT(0);
                }
            }
            WM_ERASEBKGND => {
                if input.is_some_and(|i| i.clear_black) {
                    let mut rc = RECT::default();
                    if GetClientRect(hwnd, &mut rc).is_ok() {
                        let black = HBRUSH(GetStockObject(BLACK_BRUSH).0);
                        FillRect(HDC(wparam.0 as *mut _), &rc, black);
                    }
                }
                return LRESULT(1);
            }
            _ => {}
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_hit_test_keeps_gaps_between_notch_and_badges_transparent() {
        let bounds = RECT {
            left: 100,
            top: 100,
            right: 320,
            bottom: 180,
        };
        let window = OverlayWindow::new_interactive(HWND::default(), bounds).unwrap();
        let notch = RECT {
            right: 220,
            bottom: 136,
            ..bounds
        };
        let badge = RECT {
            left: 228,
            top: 105,
            right: 256,
            bottom: 133,
        };
        let hit = |x: isize, y: isize| unsafe {
            SendMessageW(
                window.hwnd(),
                WM_NCHITTEST,
                WPARAM(0),
                LPARAM(x | (y << 16)),
            )
            .0
        };
        window.set_screen_hit_regions(vec![notch, badge]);
        assert_eq!(hit(180, 118), HTCLIENT as isize);
        assert_eq!(hit(240, 118), HTCLIENT as isize);
        assert_eq!(hit(224, 118), HTTRANSPARENT as isize);
        assert_eq!(hit(240, 147), HTTRANSPARENT as isize);
        window.set_screen_hit_bounds(notch);
        assert_eq!(hit(240, 118), HTTRANSPARENT as isize);
    }

    #[test]
    fn background_overlay_is_click_through_and_drawable() {
        let bounds = RECT {
            left: 120,
            top: 120,
            right: 320,
            bottom: 240,
        };
        let mut window = OverlayWindow::new_background(HWND::default(), bounds)
            .expect("create background overlay");
        let device = Device::new().expect("create DComp device");
        window
            .draw(&device, |_canvas, _w, _h| Ok(()))
            .expect("draw DComp frame onto WS_EX_LAYERED | WS_EX_TRANSPARENT overlay");
        window.set_visible(true);
        let hit = unsafe { WindowFromPoint(POINT { x: 200, y: 180 }) };
        assert_ne!(
            hit,
            window.hwnd(),
            "locked background overlay must be skipped by OS hit-testing"
        );
    }
}
