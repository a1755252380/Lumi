//! Zero-dependency `#![no_std]` Win11 25H2 XAML TAP (`cdylib`, < 20 KiB) for `lumi-taskbar`.
//!
//! Activated in `explorer.exe` via `InitializeXamlDiagnosticsEx`, reads desired
//! taskbar transparency modes from the host-owned shared memory page, locates
//! `Taskbar.TaskbarFrame` fill/border elements in the XAML visual tree, applies
//! `IUIElement::put_Opacity` + `put_Visibility` on the XAML UI thread, and
//! synchronously restores native appearance (`Visible`, `Opacity = 1.0`) when
//! `lumi.exe` disables TAP or exits.

#![cfg_attr(all(not(test), not(debug_assertions)), no_std)]

extern crate alloc;

mod protocol;

use alloc::{boxed::Box, collections::BTreeMap, sync::Arc, vec::Vec};
use core::{
    cell::UnsafeCell,
    ffi::c_void,
    ptr::NonNull,
    sync::atomic::{AtomicU32, AtomicUsize, Ordering},
};

use protocol::{ATTACHED, CLOSED, CLSID_U128, FAILED, MAGIC, Mode, Page, READY, object_name};

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

impl Guid {
    const fn from_u128(v: u128) -> Self {
        Self {
            data1: (v >> 96) as u32,
            data2: ((v >> 80) & 0xffff) as u16,
            data3: ((v >> 64) & 0xffff) as u16,
            data4: (v as u64).to_be_bytes(),
        }
    }
}

type Hresult = i32;

const S_OK: Hresult = 0;
const S_FALSE: Hresult = 1;
const E_NOINTERFACE: Hresult = 0x8000_4002_u32 as i32;
const E_POINTER: Hresult = 0x8000_4003_u32 as i32;
const E_FAIL: Hresult = 0x8000_4005_u32 as i32;
const E_INVALIDARG: Hresult = 0x8007_0057_u32 as i32;
const CLASS_E_CLASSNOTAVAILABLE: Hresult = 0x8004_0111_u32 as i32;

const FILE_MAP_READ_WRITE: u32 = 0x0004 | 0x0002;
const SYNCHRONIZE: u32 = 0x0010_0000;
const INFINITE: u32 = 0xFFFF_FFFF;
const WAIT_OBJECT_0: u32 = 0;

const VISIBILITY_VISIBLE: i32 = 0;
const VISIBILITY_COLLAPSED: i32 = 1;

// All IIDs verified verbatim against Windows SDK 10.0.26100.0.
const CLSID_TAP: Guid = Guid::from_u128(CLSID_U128);
const IID_IUNKNOWN: Guid = Guid::from_u128(0x0000_0000_0000_0000_c000_0000_0000_0046);
const IID_ICLASSFACTORY: Guid = Guid::from_u128(0x0000_0001_0000_0000_c000_0000_0000_0046);
const IID_IOBJECTWITHSITE: Guid = Guid::from_u128(0xfc48_01a3_2ba9_11cf_a229_00aa_003d_7352);
const IID_IXAMLDIAGNOSTICS: Guid = Guid::from_u128(0x18c9_e2b6_3f43_4116_9f2b_ff93_5d77_70d2);
const IID_IVISUALTREESERVICE: Guid = Guid::from_u128(0xa593_b11a_d17f_48bb_8f66_8391_0731_c8a5);
const IID_IVISUALTREESERVICECALLBACK: Guid =
    Guid::from_u128(0xaa7a_8931_80e4_4fec_8f3b_553f_87b4_966e);
const IID_IVISUALTREESERVICECALLBACK2: Guid =
    Guid::from_u128(0xbad9_eb88_ae77_4397_b948_5fa2_db0a_19ea);
const IID_ICOREDISPATCHER: Guid = Guid::from_u128(0x60db_2fa8_b705_4fde_a7d6_ebbb_1891_d39e);
const IID_IDISPATCHEDHANDLER: Guid = Guid::from_u128(0xd1f2_76c4_98d8_4636_bf49_eb79_5075_48e9);
const IID_IAGILEOBJECT: Guid = Guid::from_u128(0x94ea_2b94_e9cc_49e0_c0ff_ee64_ca8f_5b90);
const IID_IUIELEMENT: Guid = Guid::from_u128(0x676d_0be9_b65c_41c6_ba40_58cf_87f2_01c1);
const IID_IDESKTOPWINDOWXAMLSOURCENATIVE: Guid =
    Guid::from_u128(0x3cbc_f1bf_2f76_4e9c_96ab_e84b_3797_2554);
const GA_ROOT: u32 = 2;

#[link(name = "kernel32")]
unsafe extern "system" {
    #[cfg(all(not(test), not(debug_assertions)))]
    fn GetProcessHeap() -> *mut c_void;
    #[cfg(all(not(test), not(debug_assertions)))]
    fn HeapAlloc(heap: *mut c_void, flags: u32, bytes: usize) -> *mut u8;
    #[cfg(all(not(test), not(debug_assertions)))]
    fn HeapFree(heap: *mut c_void, flags: u32, mem: *mut c_void) -> i32;
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn GetCurrentProcessId() -> u32;
    fn OpenFileMappingW(access: u32, inherit: i32, name: *const u16) -> *mut c_void;
    fn MapViewOfFile(
        handle: *mut c_void,
        access: u32,
        offset_high: u32,
        offset_low: u32,
        bytes: usize,
    ) -> *mut c_void;
    fn UnmapViewOfFile(base: *const c_void) -> i32;
    fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> *mut c_void;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn WaitForSingleObject(handle: *mut c_void, ms: u32) -> u32;
    fn WaitForMultipleObjects(count: u32, handles: *const *mut c_void, all: i32, ms: u32) -> u32;
    fn AcquireSRWLockExclusive(lock: *mut *mut c_void);
    fn ReleaseSRWLockExclusive(lock: *mut *mut c_void);
    fn CreateThread(
        attrs: *const c_void,
        stack_size: usize,
        start: unsafe extern "system" fn(*mut c_void) -> u32,
        param: *mut c_void,
        flags: u32,
        tid: *mut u32,
    ) -> *mut c_void;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> Hresult;
    fn CoUninitialize();
}

#[link(name = "oleaut32")]
unsafe extern "system" {
    fn SysStringLen(bstr: *const u16) -> u32;
    fn SysFreeString(bstr: *mut u16);
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetAncestor(hwnd: *mut c_void, flags: u32) -> *mut c_void;
}

#[cfg(all(not(test), not(debug_assertions)))]
struct WinHeapAllocator;

#[cfg(all(not(test), not(debug_assertions)))]
unsafe impl core::alloc::GlobalAlloc for WinHeapAllocator {
    unsafe fn alloc(&self, layout: core::alloc::Layout) -> *mut u8 {
        unsafe { HeapAlloc(GetProcessHeap(), 0, layout.size().max(1)) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, _layout: core::alloc::Layout) {
        if !ptr.is_null() {
            unsafe {
                HeapFree(GetProcessHeap(), 0, ptr.cast());
            }
        }
    }
}

#[cfg(all(not(test), not(debug_assertions)))]
#[global_allocator]
static ALLOCATOR: WinHeapAllocator = WinHeapAllocator;

#[cfg(all(not(test), not(debug_assertions)))]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {
        core::hint::spin_loop();
    }
}

unsafe fn bstr_slice<'a>(bstr: *const u16) -> &'a [u16] {
    if bstr.is_null() {
        &[]
    } else {
        let len = unsafe { SysStringLen(bstr) } as usize;
        unsafe { core::slice::from_raw_parts(bstr, len) }
    }
}

#[repr(C)]
struct IUnknownVtbl {
    qi: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> Hresult,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct IClassFactoryVtbl {
    base: IUnknownVtbl,
    create_instance: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        *const Guid,
        *mut *mut c_void,
    ) -> Hresult,
    lock_server: unsafe extern "system" fn(*mut c_void, i32) -> Hresult,
}

#[repr(C)]
struct IObjectWithSiteVtbl {
    base: IUnknownVtbl,
    set_site: unsafe extern "system" fn(*mut c_void, *mut c_void) -> Hresult,
    get_site: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> Hresult,
}

#[repr(C)]
struct IXamlDiagnosticsVtbl {
    base: IUnknownVtbl,
    get_dispatcher: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> Hresult,
    _get_ui_layer: *const c_void,
    _get_application: *const c_void,
    get_inspectable_from_handle:
        unsafe extern "system" fn(*mut c_void, u64, *mut *mut c_void) -> Hresult,
    _get_handle: *const c_void,
    _hit_test: *const c_void,
    _register_instance: *const c_void,
    get_initialization_data: unsafe extern "system" fn(*mut c_void, *mut *mut u16) -> Hresult,
}

#[repr(C)]
struct IVisualTreeServiceVtbl {
    base: IUnknownVtbl,
    advise_visual_tree_change: unsafe extern "system" fn(*mut c_void, *mut c_void) -> Hresult,
    unadvise_visual_tree_change: unsafe extern "system" fn(*mut c_void, *mut c_void) -> Hresult,
}

#[repr(C)]
struct IVisualTreeServiceCallback2Vtbl {
    base: IUnknownVtbl,
    on_visual_tree_change:
        unsafe extern "system" fn(*mut c_void, ParentChildRelation, VisualElement, i32) -> Hresult,
    on_element_state_changed:
        unsafe extern "system" fn(*mut c_void, u64, i32, *const u16) -> Hresult,
}

#[repr(C)]
struct ICoreDispatcherVtbl {
    base: IUnknownVtbl,
    _get_iids: *const c_void,
    _get_runtime_class_name: *const c_void,
    _get_trust_level: *const c_void,
    _get_has_thread_access: *const c_void,
    _process_events: *const c_void,
    run_async:
        unsafe extern "system" fn(*mut c_void, i32, *mut c_void, *mut *mut c_void) -> Hresult,
}

#[repr(C)]
struct IDispatchedHandlerVtbl {
    base: IUnknownVtbl,
    invoke: unsafe extern "system" fn(*mut c_void) -> Hresult,
}

#[repr(C)]
struct IUIElementVtbl {
    base: IUnknownVtbl,
    _get_iids: *const c_void,
    _get_runtime_class_name: *const c_void,
    _get_trust_level: *const c_void,
    _get_desired_size: *const c_void,
    _get_allow_drop: *const c_void,
    _put_allow_drop: *const c_void,
    get_opacity: unsafe extern "system" fn(*mut c_void, *mut f64) -> Hresult,
    put_opacity: unsafe extern "system" fn(*mut c_void, f64) -> Hresult,
    _get_clip: *const c_void,
    _put_clip: *const c_void,
    _get_render_transform: *const c_void,
    _put_render_transform: *const c_void,
    _get_projection: *const c_void,
    _put_projection: *const c_void,
    _get_render_transform_origin: *const c_void,
    _put_render_transform_origin: *const c_void,
    _get_is_hit_test_visible: *const c_void,
    _put_is_hit_test_visible: *const c_void,
    get_visibility: unsafe extern "system" fn(*mut c_void, *mut i32) -> Hresult,
    put_visibility: unsafe extern "system" fn(*mut c_void, i32) -> Hresult,
}

#[repr(C)]
struct IDesktopWindowXamlSourceNativeVtbl {
    base: IUnknownVtbl,
    _attach_to_window: *const c_void,
    get_window_handle: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> Hresult,
}

struct ComPtr(*mut c_void);

unsafe impl Send for ComPtr {}
unsafe impl Sync for ComPtr {}

impl ComPtr {
    unsafe fn vtbl(&self) -> &IUnknownVtbl {
        unsafe { &*(*(self.0 as *const *const IUnknownVtbl)) }
    }

    unsafe fn from_borrowed(raw: *mut c_void) -> Option<Self> {
        if raw.is_null() {
            return None;
        }
        let ptr = Self(raw);
        unsafe { (ptr.vtbl().add_ref)(ptr.0) };
        Some(ptr)
    }

    fn query(&self, iid: &Guid) -> Result<Self, Hresult> {
        let mut out = core::ptr::null_mut();
        let hr = unsafe { (self.vtbl().qi)(self.0, iid, &mut out) };
        if hr < 0 || out.is_null() {
            Err(if hr < 0 { hr } else { E_NOINTERFACE })
        } else {
            Ok(Self(out))
        }
    }

    unsafe fn query_into(&self, iid: *const Guid, out: *mut *mut c_void) -> Hresult {
        unsafe { (self.vtbl().qi)(self.0, iid, out) }
    }
}

impl Clone for ComPtr {
    fn clone(&self) -> Self {
        unsafe { (self.vtbl().add_ref)(self.0) };
        Self(self.0)
    }
}

impl Drop for ComPtr {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { (self.vtbl().release)(self.0) };
        }
    }
}

struct WinHandle(*mut c_void);

unsafe impl Send for WinHandle {}
unsafe impl Sync for WinHandle {}

impl Drop for WinHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

struct TapMapping(NonNull<Page>);

unsafe impl Send for TapMapping {}
unsafe impl Sync for TapMapping {}

impl TapMapping {
    fn map(handle: &WinHandle) -> Option<Self> {
        let view = unsafe { MapViewOfFile(handle.0, FILE_MAP_READ_WRITE, 0, 0, size_of::<Page>()) };
        NonNull::new(view.cast()).map(Self)
    }

    fn page(&self) -> &Page {
        unsafe { self.0.as_ref() }
    }
}

impl Drop for TapMapping {
    fn drop(&mut self) {
        unsafe {
            UnmapViewOfFile(self.0.as_ptr().cast());
        }
    }
}

struct SrwLock<T> {
    lock: UnsafeCell<*mut c_void>,
    value: UnsafeCell<T>,
}

unsafe impl<T: Send> Send for SrwLock<T> {}
unsafe impl<T: Send> Sync for SrwLock<T> {}

impl<T> SrwLock<T> {
    const fn new(value: T) -> Self {
        Self {
            lock: UnsafeCell::new(core::ptr::null_mut()),
            value: UnsafeCell::new(value),
        }
    }

    fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        unsafe { AcquireSRWLockExclusive(self.lock.get()) };
        let result = f(unsafe { &mut *self.value.get() });
        unsafe { ReleaseSRWLockExclusive(self.lock.get()) };
        result
    }
}

static ACTIVE_OBJECTS: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DecorationKind {
    Fill,
    Border,
}

fn eq_wide_ascii(wide: &[u16], ascii: &[u8]) -> bool {
    wide.len() == ascii.len()
        && wide
            .iter()
            .zip(ascii)
            .all(|(&w, &a)| w < 128 && (w as u8).eq_ignore_ascii_case(&a))
}

fn ends_with_wide_ascii(wide: &[u16], suffix: &[u8]) -> bool {
    wide.len() >= suffix.len() && eq_wide_ascii(&wide[wide.len() - suffix.len()..], suffix)
}

fn classify_wide(type_name: &[u16], name: &[u16]) -> Option<DecorationKind> {
    if eq_wide_ascii(name, b"BackgroundStroke") || eq_wide_ascii(name, b"TaskbarFrameStroke") {
        return Some(DecorationKind::Border);
    }
    if eq_wide_ascii(name, b"BackgroundFill")
        || eq_wide_ascii(name, b"TaskbarBackground")
        || eq_wide_ascii(name, b"TaskbarFrameBackground")
        || eq_wide_ascii(type_name, b"Taskbar.TaskbarBackground")
    {
        return Some(DecorationKind::Fill);
    }
    None
}

fn is_taskbar_frame_wide(type_name: &[u16]) -> bool {
    eq_wide_ascii(type_name, b"Taskbar.TaskbarFrame")
        || ends_with_wide_ascii(type_name, b".TaskbarFrame")
}

fn identifies_taskbar(type_name: &[u16], name: &[u16]) -> bool {
    is_taskbar_frame_wide(type_name)
        || eq_wide_ascii(type_name, b"Taskbar.TaskbarBackground")
        || eq_wide_ascii(name, b"TaskbarFrameBackground")
        || eq_wide_ascii(name, b"TaskbarFrameStroke")
}

fn target_appearance(mode: Mode, kind: DecorationKind) -> (f64, i32) {
    match mode.opacity(kind == DecorationKind::Border) {
        None => (1.0, VISIBILITY_VISIBLE),
        Some(opacity) if opacity <= 0.0 => (0.0, VISIBILITY_COLLAPSED),
        Some(opacity) => (opacity, VISIBILITY_VISIBLE),
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ParentChildRelation {
    parent: u64,
    child: u64,
    child_index: u32,
}

#[repr(C)]
struct SourceInfo {
    file_name: *mut u16,
    line_number: u32,
    column_number: u32,
    char_position: u32,
    hash: *mut u16,
}

#[repr(C)]
struct VisualElement {
    handle: u64,
    src_info: SourceInfo,
    type_name: *mut u16,
    name: *mut u16,
    num_children: u32,
}

#[derive(Clone, Copy)]
struct Decoration {
    handle: u64,
    kind: DecorationKind,
    owner_hwnd: usize,
}

#[derive(Default)]
struct TaskbarNode {
    parent: u64,
    children: Vec<u64>,
}

struct TrackedTree {
    /// 全量视觉树父链（仅存轻量句柄映射），用于从任务栏装饰回溯至宿主 DesktopWindowXamlSource。
    ancestors: BTreeMap<u64, u64>,
    /// 已解析出的 XAML 岛根句柄 -> 顶层任务栏 HWND 缓存。
    root_hwnds: BTreeMap<u64, usize>,
    nodes: BTreeMap<u64, TaskbarNode>,
    decorations: [Decoration; 24],
    generation: u64,
    decoration_len: usize,
    last_mode: Option<Mode>,
    window_modes: BTreeMap<usize, Mode>,
    closing: bool,
}

impl Default for TrackedTree {
    fn default() -> Self {
        Self {
            ancestors: BTreeMap::new(),
            root_hwnds: BTreeMap::new(),
            nodes: BTreeMap::new(),
            decorations: [Decoration {
                handle: 0,
                kind: DecorationKind::Fill,
                owner_hwnd: 0,
            }; 24],
            generation: 0,
            decoration_len: 0,
            last_mode: None,
            window_modes: BTreeMap::new(),
            closing: false,
        }
    }
}

impl TrackedTree {
    fn record_ancestor(&mut self, parent: u64, handle: u64) {
        if handle != 0 && parent != 0 && handle != parent {
            self.ancestors.insert(handle, parent);
        }
    }

    fn ancestor_chain(&self, start: u64) -> Vec<u64> {
        let mut chain = Vec::new();
        let mut cur = start;
        for _ in 0..64 {
            if cur == 0 || chain.contains(&cur) {
                break;
            }
            chain.push(cur);
            let Some(&p) = self.ancestors.get(&cur) else {
                break;
            };
            cur = p;
        }
        chain
    }

    fn invalidate_confirmation(&mut self, page: &Page) {
        self.generation = self.generation.wrapping_add(1);
        let _ = page.status.compare_exchange(
            protocol::VERIFIED,
            READY,
            Ordering::AcqRel,
            Ordering::Relaxed,
        );
    }

    fn mode_for(&self, owner_hwnd: usize) -> Mode {
        if owner_hwnd != 0
            && let Some(&mode) = self.window_modes.get(&owner_hwnd)
        {
            return mode;
        }
        self.last_mode.unwrap_or(Mode::Normal)
    }

    fn on_add(
        &mut self,
        parent: u64,
        handle: u64,
        type_name: &[u16],
        name: &[u16],
    ) -> Option<DecorationKind> {
        // Explorer 的缩略图和浮层也使用 BackgroundFill / BackgroundStroke。
        // 仅从任务栏专属类型建立父子关系，不能凭通用元素名修改其他 XAML 树。
        let frame = is_taskbar_frame_wide(type_name);
        let inside = self.nodes.contains_key(&parent);
        if handle == 0
            || (!inside && !frame && !eq_wide_ascii(type_name, b"Taskbar.TaskbarBackground"))
        {
            self.on_remove(handle);
            // 普通容器只用于向上查找 XAML 岛，不能进入可修改的任务栏子树。
            // 清理旧句柄后再记录，否则全屏屏幕的原生回退会波及未识别的副屏。
            self.record_ancestor(parent, handle);
            return None;
        }
        let visual_parent = parent;
        let parent = if inside { parent } else { 0 };
        if self
            .nodes
            .get(&handle)
            .is_some_and(|node| node.parent != parent)
        {
            self.on_remove(handle);
        }
        self.record_ancestor(visual_parent, handle);
        if !self.nodes.contains_key(&handle) {
            if let Some(owner) = self.nodes.get_mut(&parent) {
                owner.children.push(handle);
            }
            self.nodes.insert(
                handle,
                TaskbarNode {
                    parent,
                    children: Vec::new(),
                },
            );
        }
        if frame {
            return None;
        }
        if let Some(kind) = classify_wide(type_name, name) {
            let cached_hwnd = self
                .ancestor_chain(handle)
                .into_iter()
                .find_map(|h| self.root_hwnds.get(&h).copied())
                .unwrap_or(0);
            if let Some(entry) = self
                .decorations
                .get_mut(..self.decoration_len)
                .and_then(|s| s.iter_mut().find(|d| d.handle == handle))
            {
                entry.kind = kind;
                if cached_hwnd != 0 {
                    entry.owner_hwnd = cached_hwnd;
                }
            } else {
                let slot = self.decorations.get_mut(self.decoration_len)?;
                *slot = Decoration {
                    handle,
                    kind,
                    owner_hwnd: cached_hwnd,
                };
                self.decoration_len += 1;
            }
            return Some(kind);
        }
        None
    }

    fn on_remove(&mut self, handle: u64) {
        self.ancestors.remove(&handle);
        self.root_hwnds.remove(&handle);
        let Some(node) = self.nodes.remove(&handle) else {
            return;
        };
        if let Some(owner) = self.nodes.get_mut(&node.parent) {
            owner.children.retain(|&child| child != handle);
        }
        // Explorer 可能只通知容器移除。按子树迭代清理，避免句柄复用和递归占用栈。
        let mut removed = node.children;
        while let Some(child) = removed.pop() {
            self.ancestors.remove(&child);
            self.root_hwnds.remove(&child);
            if let Some(node) = self.nodes.remove(&child) {
                removed.extend(node.children);
            }
        }
        let mut len = 0;
        for i in 0..self.decoration_len {
            let entry = self.decorations[i];
            if self.nodes.contains_key(&entry.handle) {
                self.decorations[len] = entry;
                len += 1;
            }
        }
        self.decoration_len = len;
    }

    fn snapshot_decorations(&self) -> ([Decoration; 24], usize) {
        (self.decorations, self.decoration_len)
    }

    fn clear(&mut self) {
        self.ancestors.clear();
        self.root_hwnds.clear();
        self.nodes.clear();
        self.decoration_len = 0;
        self.last_mode = None;
        self.window_modes.clear();
    }
}

/// 在 XAML UI 线程沿视觉树父链查询宿主 DesktopWindowXamlSource 的顶层任务栏 HWND。
unsafe fn resolve_owner_hwnd(
    diagnostics: &ComPtr,
    tree: &Arc<SrwLock<TrackedTree>>,
    handle: u64,
) -> usize {
    let chain = tree.with(|g| g.ancestor_chain(handle));
    for &anc in &chain {
        if let Some(hwnd) = tree.with(|g| g.root_hwnds.get(&anc).copied()) {
            return hwnd;
        }
        let mut insp_raw: *mut c_void = core::ptr::null_mut();
        let hr = unsafe {
            let vtbl = &*(*(diagnostics.0 as *const *const IXamlDiagnosticsVtbl));
            (vtbl.get_inspectable_from_handle)(diagnostics.0, anc, &mut insp_raw)
        };
        if hr < 0 || insp_raw.is_null() {
            continue;
        }
        let insp = ComPtr(insp_raw);
        let Ok(native) = insp.query(&IID_IDESKTOPWINDOWXAMLSOURCENATIVE) else {
            continue;
        };
        let mut island_hwnd: *mut c_void = core::ptr::null_mut();
        let hr = unsafe {
            let vtbl = &*(*(native.0 as *const *const IDesktopWindowXamlSourceNativeVtbl));
            (vtbl.get_window_handle)(native.0, &mut island_hwnd)
        };
        if hr >= 0 && !island_hwnd.is_null() {
            let root = unsafe { GetAncestor(island_hwnd, GA_ROOT) };
            let hwnd = if root.is_null() {
                island_hwnd as usize
            } else {
                root as usize
            };
            if hwnd != 0 {
                tree.with(|g| {
                    g.root_hwnds.insert(anc, hwnd);
                    for d in g.decorations.iter_mut().take(g.decoration_len) {
                        if d.handle == handle {
                            d.owner_hwnd = hwnd;
                        }
                    }
                });
                return hwnd;
            }
        }
    }
    0
}

/// Applies `IUIElement::put_Opacity` and `put_Visibility` on the XAML UI thread.
unsafe fn apply_one(diagnostics: &ComPtr, dec: Decoration, mode: Mode) -> bool {
    let mut insp_raw: *mut c_void = core::ptr::null_mut();
    let hr = unsafe {
        let vtbl = &*(*(diagnostics.0 as *const *const IXamlDiagnosticsVtbl));
        (vtbl.get_inspectable_from_handle)(diagnostics.0, dec.handle, &mut insp_raw)
    };
    if hr < 0 || insp_raw.is_null() {
        return false;
    }
    let insp = ComPtr(insp_raw);

    let Ok(ui_element) = insp.query(&IID_IUIELEMENT) else {
        return false;
    };
    let (opacity, visibility) = target_appearance(mode, dec.kind);
    unsafe {
        let vtbl = &*(*(ui_element.0 as *const *const IUIElementVtbl));
        let mut current = 0.0;
        let mut visible = 0;
        // 已匹配时不触发 XAML 属性变更，写入后再读回，避免将调度成功当作生效。
        if (vtbl.get_opacity)(ui_element.0, &mut current) < 0 || (current - opacity).abs() > 1e-5 {
            (vtbl.put_opacity)(ui_element.0, opacity);
        }
        if (vtbl.get_visibility)(ui_element.0, &mut visible) < 0 || visible != visibility {
            (vtbl.put_visibility)(ui_element.0, visibility);
        }
        (vtbl.get_opacity)(ui_element.0, &mut current) >= 0
            && (current - opacity).abs() <= 1e-5
            && (vtbl.get_visibility)(ui_element.0, &mut visible) >= 0
            && visible == visibility
    }
}

unsafe fn apply_all(diagnostics: &ComPtr, tree: &Arc<SrwLock<TrackedTree>>, page: Option<&Page>) {
    let ((items, len), generation, mut missing) = tree.with(|g| {
        (
            g.snapshot_decorations(),
            g.generation,
            g.window_modes
                .iter()
                .filter_map(|(&hwnd, &mode)| (mode != Mode::Normal).then_some(hwnd))
                .collect::<Vec<_>>(),
        )
    });
    let mut verified = !missing.is_empty();
    for mut dec in items.iter().take(len).copied() {
        if page.is_some() && dec.owner_hwnd == 0 {
            dec.owner_hwnd = unsafe { resolve_owner_hwnd(diagnostics, tree, dec.handle) };
        }
        let mode = if page.is_some() {
            tree.with(|g| g.mode_for(dec.owner_hwnd))
        } else {
            Mode::Normal
        };
        verified &= unsafe { apply_one(diagnostics, dec, mode) };
        if dec.kind == DecorationKind::Fill && mode != Mode::Normal {
            missing.retain(|&hwnd| hwnd != dec.owner_hwnd);
        }
    }
    if let Some(page) = page
        && verified
        && missing.is_empty()
    {
        // COM 调用期间可收到下一批请求，旧结果不能确认新一轮。
        tree.with(|g| {
            if !g.closing && g.generation == generation {
                let _ = page.status.compare_exchange(
                    READY,
                    protocol::VERIFIED,
                    Ordering::Release,
                    Ordering::Relaxed,
                );
            }
        });
    }
}

struct UiSubscription {
    diagnostics: ComPtr,
    service: ComPtr,
    callback: ComPtr,
}

impl UiSubscription {
    fn unadvise(&self) -> Hresult {
        unsafe {
            let vtbl = &*(*(self.service.0 as *const *const IVisualTreeServiceVtbl));
            (vtbl.unadvise_visual_tree_change)(self.service.0, self.callback.0)
        }
    }
}

type Subscription = Arc<SrwLock<Option<UiSubscription>>>;

#[repr(C)]
struct RawDispatchedHandler {
    vtbl: *const IDispatchedHandlerVtbl,
    refs: AtomicU32,
    subscription: Subscription,
    mapping: Arc<TapMapping>,
    tree: Arc<SrwLock<TrackedTree>>,
    shutdown: bool,
}

impl RawDispatchedHandler {
    const VTBL: IDispatchedHandlerVtbl = IDispatchedHandlerVtbl {
        base: IUnknownVtbl {
            qi: Self::qi,
            add_ref: Self::add_ref,
            release: Self::release_raw,
        },
        invoke: Self::invoke,
    };

    fn schedule(ctx: &SessionContext, shutdown: bool) -> bool {
        ACTIVE_OBJECTS.fetch_add(1, Ordering::AcqRel);
        let handler = Box::into_raw(Box::new(Self {
            vtbl: &Self::VTBL,
            refs: AtomicU32::new(1),
            subscription: Arc::clone(&ctx.subscription),
            mapping: Arc::clone(&ctx.mapping),
            tree: Arc::clone(&ctx.tree),
            shutdown,
        }));
        let mut async_action: *mut c_void = core::ptr::null_mut();
        unsafe {
            let vtbl = &*(*(ctx.dispatcher.0 as *const *const ICoreDispatcherVtbl));
            let hr = (vtbl.run_async)(ctx.dispatcher.0, 0, handler.cast(), &mut async_action);
            if !async_action.is_null() {
                let unk = &*(*(async_action as *const *const IUnknownVtbl));
                (unk.release)(async_action);
            }
            Self::release_raw(handler.cast());
            hr >= 0
        }
    }

    unsafe extern "system" fn qi(
        this: *mut c_void,
        iid: *const Guid,
        out: *mut *mut c_void,
    ) -> Hresult {
        if out.is_null() {
            return E_POINTER;
        }
        unsafe { *out = core::ptr::null_mut() };
        if iid.is_null() {
            return E_INVALIDARG;
        }
        let iid = unsafe { *iid };
        if iid == IID_IUNKNOWN || iid == IID_IDISPATCHEDHANDLER || iid == IID_IAGILEOBJECT {
            unsafe {
                Self::add_ref(this);
                *out = this;
            }
            S_OK
        } else {
            E_NOINTERFACE
        }
    }

    unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
        let obj = unsafe { &*(this as *const Self) };
        obj.refs.fetch_add(1, Ordering::Relaxed) + 1
    }

    unsafe extern "system" fn release_raw(this: *mut c_void) -> u32 {
        let obj = unsafe { &*(this as *const Self) };
        let prev = obj.refs.fetch_sub(1, Ordering::AcqRel);
        if prev == 1 {
            drop(unsafe { Box::from_raw(this as *mut Self) });
            ACTIVE_OBJECTS.fetch_sub(1, Ordering::AcqRel);
        }
        prev - 1
    }

    unsafe extern "system" fn invoke(this: *mut c_void) -> Hresult {
        let obj = unsafe { &*(this as *const Self) };
        if obj.shutdown {
            // Taking the subscription guards teardown against duplicate invocations.
            if let Some(subscription) = obj.subscription.with(Option::take) {
                unsafe { apply_all(&subscription.diagnostics, &obj.tree, None) };
                let status = if subscription.unadvise() >= 0 {
                    CLOSED
                } else {
                    FAILED
                };
                obj.tree.with(TrackedTree::clear);
                obj.mapping.page().status.store(status, Ordering::Release);
            }
        } else if !obj.tree.with(|tree| tree.closing)
            && let Some(diagnostics) = obj
                .subscription
                .with(|sub| sub.as_ref().map(|sub| sub.diagnostics.clone()))
        {
            unsafe { apply_all(&diagnostics, &obj.tree, Some(obj.mapping.page())) };
        }
        S_OK
    }
}

/// Owned by the background watch thread so the TAP session outlives
/// `InitializeXamlDiagnosticsEx` releasing `IObjectWithSite`, and tears down
/// cleanly as soon as the host signals `stop` or exits.
struct SessionContext {
    mapping: Arc<TapMapping>,
    change: WinHandle,
    stop: WinHandle,
    owner: WinHandle,
    subscription: Subscription,
    dispatcher: ComPtr,
    tree: Arc<SrwLock<TrackedTree>>,
}

fn start_session(site: &ComPtr) -> Result<(), Hresult> {
    let diagnostics = site.query(&IID_IXAMLDIAGNOSTICS)?;
    let service = site.query(&IID_IVISUALTREESERVICE)?;
    let dispatcher = unsafe {
        let mut raw_disp: *mut c_void = core::ptr::null_mut();
        let vtbl = &*(*(diagnostics.0 as *const *const IXamlDiagnosticsVtbl));
        if (vtbl.get_dispatcher)(diagnostics.0, &mut raw_disp) >= 0 && !raw_disp.is_null() {
            let insp = ComPtr(raw_disp);
            insp.query(&IID_ICOREDISPATCHER).ok()
        } else {
            None
        }
    }
    .ok_or(E_FAIL)?;
    // An agile dispatcher can safely receive RunAsync calls from the MTA worker.
    dispatcher.query(&IID_IAGILEOBJECT)?;

    let mut init_data: *mut u16 = core::ptr::null_mut();
    let hr = unsafe {
        let vtbl = &*(*(diagnostics.0 as *const *const IXamlDiagnosticsVtbl));
        (vtbl.get_initialization_data)(diagnostics.0, &mut init_data)
    };
    if hr < 0 {
        return Err(hr);
    }
    let token = unsafe { bstr_slice(init_data) };
    let page_name = object_name(token, b'M' as u16);
    let change_name = object_name(token, b'C' as u16);
    let stop_name = object_name(token, b'S' as u16);
    if !init_data.is_null() {
        unsafe { SysFreeString(init_data) };
    }
    let (Some(page_name), Some(change_name), Some(stop_name)) = (page_name, change_name, stop_name)
    else {
        return Err(E_INVALIDARG);
    };

    let file_raw = unsafe { OpenFileMappingW(FILE_MAP_READ_WRITE, 0, page_name.as_ptr()) };
    if file_raw.is_null() {
        return Err(E_FAIL);
    }
    let file = WinHandle(file_raw);
    let mapping = Arc::new(TapMapping::map(&file).ok_or(E_FAIL)?);
    let page = mapping.page();
    if page.magic.load(Ordering::Acquire) != MAGIC
        || page.target.load(Ordering::Acquire) != unsafe { GetCurrentProcessId() }
    {
        return Err(E_INVALIDARG);
    }
    let owner_pid = page.owner.load(Ordering::Acquire);
    let change_raw = unsafe { OpenEventW(SYNCHRONIZE, 0, change_name.as_ptr()) };
    if change_raw.is_null() {
        return Err(E_FAIL);
    }
    let change = WinHandle(change_raw);
    let stop_raw = unsafe { OpenEventW(SYNCHRONIZE, 0, stop_name.as_ptr()) };
    if stop_raw.is_null() {
        return Err(E_FAIL);
    }
    let stop = WinHandle(stop_raw);
    let owner_raw = unsafe { OpenProcess(SYNCHRONIZE, 0, owner_pid) };
    if owner_raw.is_null() {
        return Err(E_FAIL);
    }
    let owner = WinHandle(owner_raw);
    // A delayed SetSite may arrive after the host has rejected this candidate.
    if unsafe { WaitForSingleObject(stop.0, 0) } == WAIT_OBJECT_0 {
        page.status.store(CLOSED, Ordering::Release);
        return Err(E_FAIL);
    }

    let tree = Arc::new(SrwLock::new(TrackedTree::default()));
    let subscription = Arc::new(SrwLock::new(None));
    let callback = ComPtr(
        RawTreeCallback::new(
            diagnostics.clone(),
            Arc::clone(&tree),
            Arc::clone(&mapping),
            Arc::clone(&subscription),
        )
        .cast(),
    );
    page.status.store(ATTACHED, Ordering::Release);
    let hr = unsafe {
        let vtbl = &*(*(service.0 as *const *const IVisualTreeServiceVtbl));
        (vtbl.advise_visual_tree_change)(service.0, callback.0)
    };
    if hr < 0 {
        page.status.store(FAILED, Ordering::Release);
        return Err(hr);
    }
    subscription.with(|current| {
        *current = Some(UiSubscription {
            diagnostics,
            service,
            callback,
        })
    });
    ACTIVE_OBJECTS.fetch_add(1, Ordering::AcqRel);

    let ctx = Box::into_raw(Box::new(SessionContext {
        mapping,
        change,
        stop,
        owner,
        subscription,
        dispatcher,
        tree,
    }));
    let thread_raw = unsafe {
        CreateThread(
            core::ptr::null(),
            0,
            watch_thread_proc,
            ctx.cast(),
            0,
            core::ptr::null_mut(),
        )
    };
    if thread_raw.is_null() {
        let ctx = unsafe { Box::from_raw(ctx) };
        if let Some(subscription) = ctx.subscription.with(Option::take) {
            subscription.unadvise();
        }
        ctx.mapping.page().status.store(FAILED, Ordering::Release);
        ACTIVE_OBJECTS.fetch_sub(1, Ordering::AcqRel);
        return Err(E_FAIL);
    }
    unsafe { CloseHandle(thread_raw) };
    Ok(())
}

unsafe extern "system" fn watch_thread_proc(param: *mut c_void) -> u32 {
    let init = unsafe { CoInitializeEx(core::ptr::null_mut(), 0) };
    let ctx = unsafe { Box::from_raw(param as *mut SessionContext) };
    if init < 0 {
        ctx.mapping.page().status.store(FAILED, Ordering::Release);
        drop(ctx);
        ACTIVE_OBJECTS.fetch_sub(1, Ordering::AcqRel);
        return 0;
    }
    let handles = [ctx.stop.0, ctx.change.0, ctx.owner.0];

    loop {
        if matches!(
            ctx.mapping.page().status.load(Ordering::Acquire),
            READY | protocol::VERIFIED
        ) && sync_slots(&ctx.mapping, &ctx.tree)
            && !RawDispatchedHandler::schedule(&ctx, false)
        {
            // 调度器可能随 Explorer 的 XAML 岛销毁。不能让失效会话继续报告 READY。
            ctx.mapping.page().status.store(FAILED, Ordering::Release);
            break;
        }
        let wait =
            unsafe { WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, INFINITE) };
        if wait == WAIT_OBJECT_0 || wait == WAIT_OBJECT_0 + 2 {
            break;
        }
        if wait != WAIT_OBJECT_0 + 1 {
            ctx.mapping.page().status.store(FAILED, Ordering::Release);
            break;
        }
    }

    ctx.tree.with(|tree| tree.closing = true);
    if !RawDispatchedHandler::schedule(&ctx, true) {
        ctx.mapping.page().status.store(FAILED, Ordering::Release);
    }
    drop(ctx);
    unsafe { CoUninitialize() };
    ACTIVE_OBJECTS.fetch_sub(1, Ordering::AcqRel);
    0
}

fn sync_slots(mapping: &TapMapping, tree: &Arc<SrwLock<TrackedTree>>) -> bool {
    let mut per_window = BTreeMap::new();
    tree.with(|guard| {
        guard.invalidate_confirmation(mapping.page());
        let desired = collect_slot_modes(&mapping.page().slots, &mut per_window);
        let changed = guard.last_mode != desired || guard.window_modes != per_window;
        guard.last_mode = desired;
        guard.window_modes = per_window;
        changed || desired.is_some()
    })
}

fn collect_slot_modes(
    slots: &[protocol::Slot],
    per_window: &mut BTreeMap<usize, Mode>,
) -> Option<Mode> {
    // 无法确认装饰节点归属 HWND 时，回退到共享层“原生优先”策略；
    // 已映射 HWND 的装饰则按 per_window 逐屏独立应用。
    let priority = |mode| match mode {
        Mode::Normal => 0,
        Mode::Clear => 1,
        Mode::Blur => 2,
        Mode::AcrylicDark => 3,
        Mode::AcrylicLight => 4,
    };
    let mut desired: Option<Mode> = None;
    for slot in slots {
        let window = slot.window.load(Ordering::Acquire);
        let req = slot.request.load(Ordering::Acquire);
        if window == 0 {
            continue;
        }
        if let Some(mode) = Mode::decode(req) {
            per_window.insert(window, mode);
            if desired.is_none_or(|current| priority(mode) < priority(current)) {
                desired = Some(mode);
            }
            // 回执仅表示已读取请求，即使已有更高优先级也要处理剩余槽位。
            slot.reply.store(req, Ordering::Release);
        }
    }
    desired
}

#[cfg(test)]
fn shared_mode(slots: &[protocol::Slot]) -> Option<Mode> {
    let mut map = BTreeMap::new();
    collect_slot_modes(slots, &mut map)
}

#[repr(C)]
struct RawTreeCallback {
    vtbl: *const IVisualTreeServiceCallback2Vtbl,
    refs: AtomicU32,
    diagnostics: ComPtr,
    tree: Arc<SrwLock<TrackedTree>>,
    mapping: Arc<TapMapping>,
    // Retain the STA subscription until its dispatcher can perform shutdown.
    _subscription: Subscription,
}

impl RawTreeCallback {
    const VTBL: IVisualTreeServiceCallback2Vtbl = IVisualTreeServiceCallback2Vtbl {
        base: IUnknownVtbl {
            qi: Self::qi,
            add_ref: Self::add_ref,
            release: Self::release_raw,
        },
        on_visual_tree_change: Self::on_change,
        on_element_state_changed: Self::on_state,
    };

    fn new(
        diagnostics: ComPtr,
        tree: Arc<SrwLock<TrackedTree>>,
        mapping: Arc<TapMapping>,
        subscription: Subscription,
    ) -> *mut Self {
        ACTIVE_OBJECTS.fetch_add(1, Ordering::AcqRel);
        Box::into_raw(Box::new(Self {
            vtbl: &Self::VTBL,
            refs: AtomicU32::new(1),
            diagnostics,
            tree,
            mapping,
            _subscription: subscription,
        }))
    }

    unsafe extern "system" fn qi(
        this: *mut c_void,
        iid: *const Guid,
        out: *mut *mut c_void,
    ) -> Hresult {
        if out.is_null() {
            return E_POINTER;
        }
        unsafe { *out = core::ptr::null_mut() };
        if iid.is_null() {
            return E_INVALIDARG;
        }
        let iid = unsafe { *iid };
        if iid == IID_IUNKNOWN
            || iid == IID_IVISUALTREESERVICECALLBACK
            || iid == IID_IVISUALTREESERVICECALLBACK2
            || iid == IID_IAGILEOBJECT
        {
            unsafe {
                Self::add_ref(this);
                *out = this;
            }
            S_OK
        } else {
            E_NOINTERFACE
        }
    }

    unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
        let obj = unsafe { &*(this as *const Self) };
        obj.refs.fetch_add(1, Ordering::Relaxed) + 1
    }

    unsafe extern "system" fn release_raw(this: *mut c_void) -> u32 {
        let obj = unsafe { &*(this as *const Self) };
        let prev = obj.refs.fetch_sub(1, Ordering::AcqRel);
        if prev == 1 {
            drop(unsafe { Box::from_raw(this as *mut Self) });
            ACTIVE_OBJECTS.fetch_sub(1, Ordering::AcqRel);
        }
        prev - 1
    }

    unsafe extern "system" fn on_change(
        this: *mut c_void,
        relation: ParentChildRelation,
        element: VisualElement,
        mutation_type: i32,
    ) -> Hresult {
        let obj = unsafe { &*(this as *const Self) };
        let added = obj.tree.with(|guard| match mutation_type {
            0 => {
                let ty = unsafe { bstr_slice(element.type_name) };
                let name = unsafe { bstr_slice(element.name) };
                if guard.closing {
                    return None;
                }
                let kind = guard.on_add(relation.parent, element.handle, ty, name);
                if identifies_taskbar(ty, name) {
                    let _ = obj.mapping.page().status.compare_exchange(
                        ATTACHED,
                        READY,
                        Ordering::Release,
                        Ordering::Relaxed,
                    );
                }
                if kind.is_some() {
                    guard.invalidate_confirmation(obj.mapping.page());
                }
                kind.map(|k| (k, element.handle))
            }
            1 => {
                let previous = guard.decoration_len;
                guard.on_remove(element.handle);
                if previous != guard.decoration_len {
                    guard.invalidate_confirmation(obj.mapping.page());
                }
                None
            }
            _ => None,
        });
        if let Some((kind, handle)) = added {
            let owner_hwnd = unsafe { resolve_owner_hwnd(&obj.diagnostics, &obj.tree, handle) };
            let mode = obj.tree.with(|g| g.mode_for(owner_hwnd));
            if mode != Mode::Normal {
                unsafe {
                    apply_one(
                        &obj.diagnostics,
                        Decoration {
                            handle,
                            kind,
                            owner_hwnd,
                        },
                        mode,
                    );
                }
            }
        }
        S_OK
    }

    unsafe extern "system" fn on_state(
        _this: *mut c_void,
        _element: u64,
        _element_state: i32,
        _context: *const u16,
    ) -> Hresult {
        S_OK
    }
}

#[repr(C)]
struct RawTapSite {
    vtbl: *const IObjectWithSiteVtbl,
    refs: AtomicU32,
    site: SrwLock<Option<ComPtr>>,
}

impl RawTapSite {
    const VTBL: IObjectWithSiteVtbl = IObjectWithSiteVtbl {
        base: IUnknownVtbl {
            qi: Self::qi,
            add_ref: Self::add_ref,
            release: Self::release_raw,
        },
        set_site: Self::set_site,
        get_site: Self::get_site,
    };

    fn new() -> *mut Self {
        ACTIVE_OBJECTS.fetch_add(1, Ordering::AcqRel);
        Box::into_raw(Box::new(Self {
            vtbl: &Self::VTBL,
            refs: AtomicU32::new(1),
            site: SrwLock::new(None),
        }))
    }

    unsafe extern "system" fn qi(
        this: *mut c_void,
        iid: *const Guid,
        out: *mut *mut c_void,
    ) -> Hresult {
        if out.is_null() {
            return E_POINTER;
        }
        unsafe { *out = core::ptr::null_mut() };
        if iid.is_null() {
            return E_INVALIDARG;
        }
        let iid = unsafe { *iid };
        if iid == IID_IUNKNOWN || iid == IID_IOBJECTWITHSITE {
            unsafe {
                Self::add_ref(this);
                *out = this;
            }
            S_OK
        } else {
            E_NOINTERFACE
        }
    }

    unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
        let obj = unsafe { &*(this as *const Self) };
        obj.refs.fetch_add(1, Ordering::Relaxed) + 1
    }

    unsafe extern "system" fn release_raw(this: *mut c_void) -> u32 {
        let obj = unsafe { &*(this as *const Self) };
        let prev = obj.refs.fetch_sub(1, Ordering::AcqRel);
        if prev == 1 {
            drop(unsafe { Box::from_raw(this as *mut Self) });
            ACTIVE_OBJECTS.fetch_sub(1, Ordering::AcqRel);
        }
        prev - 1
    }

    unsafe extern "system" fn set_site(this: *mut c_void, punksite: *mut c_void) -> Hresult {
        let obj = unsafe { &*(this as *const Self) };
        let next = unsafe { ComPtr::from_borrowed(punksite) };
        obj.site.with(|site| *site = next.clone());
        if let Some(unknown) = next
            && let Err(hr) = start_session(&unknown)
        {
            return hr;
        }
        S_OK
    }

    unsafe extern "system" fn get_site(
        this: *mut c_void,
        riid: *const Guid,
        ppvsite: *mut *mut c_void,
    ) -> Hresult {
        if riid.is_null() || ppvsite.is_null() {
            return E_POINTER;
        }
        unsafe { *ppvsite = core::ptr::null_mut() };
        let obj = unsafe { &*(this as *const Self) };
        obj.site.with(|guard| match guard.as_ref() {
            Some(site) => unsafe { site.query_into(riid, ppvsite) },
            None => E_NOINTERFACE,
        })
    }
}

#[repr(C)]
struct RawClassFactory {
    vtbl: *const IClassFactoryVtbl,
    refs: AtomicU32,
}

impl RawClassFactory {
    const VTBL: IClassFactoryVtbl = IClassFactoryVtbl {
        base: IUnknownVtbl {
            qi: Self::qi,
            add_ref: Self::add_ref,
            release: Self::release_raw,
        },
        create_instance: Self::create_instance,
        lock_server: Self::lock_server,
    };

    fn new() -> *mut Self {
        ACTIVE_OBJECTS.fetch_add(1, Ordering::AcqRel);
        Box::into_raw(Box::new(Self {
            vtbl: &Self::VTBL,
            refs: AtomicU32::new(1),
        }))
    }

    unsafe extern "system" fn qi(
        this: *mut c_void,
        iid: *const Guid,
        out: *mut *mut c_void,
    ) -> Hresult {
        if out.is_null() {
            return E_POINTER;
        }
        unsafe { *out = core::ptr::null_mut() };
        if iid.is_null() {
            return E_INVALIDARG;
        }
        let iid = unsafe { *iid };
        if iid == IID_IUNKNOWN || iid == IID_ICLASSFACTORY {
            unsafe {
                Self::add_ref(this);
                *out = this;
            }
            S_OK
        } else {
            E_NOINTERFACE
        }
    }

    unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
        let obj = unsafe { &*(this as *const Self) };
        obj.refs.fetch_add(1, Ordering::Relaxed) + 1
    }

    unsafe extern "system" fn release_raw(this: *mut c_void) -> u32 {
        let obj = unsafe { &*(this as *const Self) };
        let prev = obj.refs.fetch_sub(1, Ordering::AcqRel);
        if prev == 1 {
            drop(unsafe { Box::from_raw(this as *mut Self) });
            ACTIVE_OBJECTS.fetch_sub(1, Ordering::AcqRel);
        }
        prev - 1
    }

    unsafe extern "system" fn create_instance(
        _this: *mut c_void,
        punkouter: *mut c_void,
        riid: *const Guid,
        ppvobject: *mut *mut c_void,
    ) -> Hresult {
        if riid.is_null() || ppvobject.is_null() {
            return E_POINTER;
        }
        unsafe { *ppvobject = core::ptr::null_mut() };
        if !punkouter.is_null() {
            return E_NOINTERFACE;
        }
        let site = RawTapSite::new();
        let hr = unsafe { RawTapSite::qi(site.cast(), riid, ppvobject) };
        unsafe { RawTapSite::release_raw(site.cast()) };
        hr
    }

    unsafe extern "system" fn lock_server(_this: *mut c_void, flock: i32) -> Hresult {
        if flock != 0 {
            ACTIVE_OBJECTS.fetch_add(1, Ordering::AcqRel);
        } else {
            ACTIVE_OBJECTS.fetch_sub(1, Ordering::AcqRel);
        }
        S_OK
    }
}

/// COM entry point for `InitializeXamlDiagnosticsEx`.
///
/// # Safety
/// `rclsid`, `riid`, and `ppv` must either be null or valid pointers per COM `DllGetClassObject` ABI.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(
    rclsid: *const Guid,
    riid: *const Guid,
    ppv: *mut *mut c_void,
) -> Hresult {
    if ppv.is_null() {
        return E_POINTER;
    }
    unsafe { *ppv = core::ptr::null_mut() };
    if rclsid.is_null() || riid.is_null() {
        return E_INVALIDARG;
    }
    if unsafe { *rclsid } != CLSID_TAP {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let factory = RawClassFactory::new();
    let hr = unsafe { RawClassFactory::qi(factory.cast(), riid, ppv) };
    unsafe { RawClassFactory::release_raw(factory.cast()) };
    hr
}

/// COM unload check entry point.
///
/// # Safety
/// Safe to call from COM runtime per `DllCanUnloadNow` ABI.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllCanUnloadNow() -> Hresult {
    if ACTIVE_OBJECTS.load(Ordering::Acquire) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_xaml_respects_native_regardless_of_slot_order() {
        let slot = |mode: Mode| protocol::Slot {
            window: 1.into(),
            request: mode.encode(1).into(),
            reply: 0.into(),
        };
        for (a, b) in [(Mode::Normal, Mode::Clear), (Mode::Clear, Mode::Normal)] {
            let slots = [slot(a), slot(b)];
            assert_eq!(shared_mode(&slots), Some(Mode::Normal));
            assert!(slots.iter().all(|s| s.reply.load(Ordering::Acquire) != 0));
        }
        assert_eq!(shared_mode(&[]), None);
        assert_eq!(
            shared_mode(&[slot(Mode::Clear), slot(Mode::Blur)]),
            Some(Mode::Clear)
        );
        let stale = slot(Mode::Normal);
        stale.window.store(0, Ordering::Release);
        assert_eq!(shared_mode(&[stale, slot(Mode::Blur)]), Some(Mode::Blur));
    }

    fn wide(s: &str) -> alloc::vec::Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn generic_island_decorations_do_not_confirm_taskbar_discovery() {
        let fill: Vec<_> = "BackgroundFill".encode_utf16().collect();
        let rectangle: Vec<_> = "Windows.UI.Xaml.Shapes.Rectangle".encode_utf16().collect();
        let frame: Vec<_> = "Taskbar.TaskbarFrame".encode_utf16().collect();
        let border: Vec<_> = "TaskbarFrameStroke".encode_utf16().collect();
        assert!(!identifies_taskbar(&rectangle, &fill));
        assert!(identifies_taskbar(&frame, &[]));
        assert!(identifies_taskbar(&rectangle, &border));
    }

    #[test]
    fn classifies_taskbar_frame_fill_and_stroke_elements() {
        assert!(is_taskbar_frame_wide(&wide("Taskbar.TaskbarFrame")));
        assert!(!is_taskbar_frame_wide(&wide(
            "Windows.UI.Xaml.Controls.Grid"
        )));
        assert_eq!(
            classify_wide(
                &wide("Windows.UI.Xaml.Shapes.Rectangle"),
                &wide("BackgroundFill")
            ),
            Some(DecorationKind::Fill)
        );
        assert_eq!(
            classify_wide(
                &wide("Windows.UI.Xaml.Shapes.Rectangle"),
                &wide("BackgroundStroke")
            ),
            Some(DecorationKind::Border)
        );
        assert_eq!(
            classify_wide(
                &wide("Windows.UI.Xaml.Controls.TextBlock"),
                &wide("ClockText")
            ),
            None
        );
    }

    #[test]
    fn tracks_taskbar_frame_descendants_and_cleans_up_on_remove() {
        let mut tree = TrackedTree::default();
        tree.on_add(0, 10, &wide("Taskbar.TaskbarFrame"), &wide("RootFrame"));
        tree.on_add(
            10,
            20,
            &wide("Windows.UI.Xaml.Controls.Grid"),
            &wide("RootGrid"),
        );
        tree.on_add(
            20,
            30,
            &wide("Windows.UI.Xaml.Shapes.Rectangle"),
            &wide("BackgroundFill"),
        );
        tree.on_add(
            20,
            31,
            &wide("Windows.UI.Xaml.Shapes.Rectangle"),
            &wide("BackgroundStroke"),
        );
        assert!(
            tree.decorations[..tree.decoration_len]
                .iter()
                .any(|d| d.handle == 30 && d.kind == DecorationKind::Fill)
        );
        assert!(
            tree.decorations[..tree.decoration_len]
                .iter()
                .any(|d| d.handle == 31 && d.kind == DecorationKind::Border)
        );
        tree.on_remove(30);
        assert!(
            !tree.decorations[..tree.decoration_len]
                .iter()
                .any(|d| d.handle == 30)
        );
    }

    #[test]
    fn preview_backgrounds_remain_native_even_after_frame_rebuild() {
        let mut tree = TrackedTree::default();
        let rect = wide("Windows.UI.Xaml.Shapes.Rectangle");
        tree.on_add(0, 1, &wide("Taskbar.TaskbarFrame"), &[]);
        tree.on_add(1, 2, &wide("Grid"), &[]);
        tree.on_add(2, 3, &rect, &wide("BackgroundFill"));
        for name in ["BackgroundFill", "BackgroundStroke", "TaskbarFrameStroke"] {
            assert_eq!(tree.on_add(90, 91, &rect, &wide(name)), None);
        }
        assert_eq!(tree.decoration_len, 1);
        tree.on_remove(1);
        assert_eq!(tree.decoration_len, 0);
        assert_eq!(tree.on_add(2, 3, &rect, &wide("BackgroundFill")), None);
        tree.on_add(0, 1, &wide("Taskbar.TaskbarFrame"), &[]);
        assert_eq!(
            tree.on_add(1, 3, &rect, &wide("BackgroundFill")),
            Some(DecorationKind::Fill)
        );
    }

    #[test]
    fn maps_mode_to_opacity_and_visibility() {
        assert_eq!(
            target_appearance(Mode::Normal, DecorationKind::Fill),
            (1.0, VISIBILITY_VISIBLE)
        );
        assert_eq!(
            target_appearance(Mode::Clear, DecorationKind::Fill),
            (0.0, VISIBILITY_COLLAPSED)
        );
        assert_eq!(
            target_appearance(Mode::Clear, DecorationKind::Border),
            (0.0, VISIBILITY_COLLAPSED)
        );
        assert_eq!(
            target_appearance(Mode::AcrylicDark, DecorationKind::Fill),
            (0.0, VISIBILITY_COLLAPSED)
        );
        assert_eq!(
            target_appearance(Mode::AcrylicDark, DecorationKind::Border),
            (0.20, VISIBILITY_VISIBLE)
        );
    }

    #[test]
    fn dll_get_class_object_rejects_unknown_clsid_and_unloads_cleanly() {
        let mut out: *mut c_void = core::ptr::null_mut();
        let wrong = Guid::from_u128(1);
        let hr = unsafe { DllGetClassObject(&wrong, &IID_ICLASSFACTORY, &mut out) };
        assert_eq!(hr, CLASS_E_CLASSNOTAVAILABLE);
        assert!(out.is_null());
        assert_eq!(unsafe { DllCanUnloadNow() }, S_OK);
    }

    #[test]
    fn per_monitor_hwnd_mapping_isolates_monitors_and_falls_back_safely() {
        let mut tree = TrackedTree::default();
        // 模拟两块屏幕各自的 XAML 岛根句柄 -> 任务栏 HWND 缓存
        tree.root_hwnds.insert(10, 0x1001);
        tree.root_hwnds.insert(20, 0x2002);
        // 岛根与任务栏之间还有普通容器，必须通过真实的添加路径保留归属链。
        let grid = wide("Windows.UI.Xaml.Controls.Grid");
        assert_eq!(tree.on_add(10, 13, &grid, &[]), None);
        assert_eq!(tree.on_add(20, 23, &grid, &[]), None);

        let frame = wide("Taskbar.TaskbarFrame");
        let rect = wide("Windows.UI.Xaml.Shapes.Rectangle");
        let fill = wide("BackgroundFill");

        tree.on_add(13, 11, &frame, &[]);
        assert_eq!(
            tree.on_add(11, 12, &rect, &fill),
            Some(DecorationKind::Fill)
        );
        tree.on_add(23, 21, &frame, &[]);
        assert_eq!(
            tree.on_add(21, 22, &rect, &fill),
            Some(DecorationKind::Fill)
        );

        // 屏幕 1 回退原生，屏幕 2 保持透明；未归属装饰回退共享层原生优先
        tree.last_mode = Some(Mode::Normal);
        tree.window_modes.insert(0x1001, Mode::Normal);
        tree.window_modes.insert(0x2002, Mode::Clear);

        let (decs, len) = tree.snapshot_decorations();
        assert_eq!(len, 2);
        assert_eq!(decs[0].owner_hwnd, 0x1001);
        assert_eq!(decs[1].owner_hwnd, 0x2002);
        assert_eq!(tree.mode_for(decs[0].owner_hwnd), Mode::Normal);
        assert_eq!(tree.mode_for(decs[1].owner_hwnd), Mode::Clear);
        assert_eq!(tree.mode_for(0), Mode::Normal);

        // 移除屏幕 1 节点不影响屏幕 2 的归属与装饰
        tree.on_remove(11);
        let (decs, len) = tree.snapshot_decorations();
        assert_eq!(len, 1);
        assert_eq!(decs[0].owner_hwnd, 0x2002);
    }
}
