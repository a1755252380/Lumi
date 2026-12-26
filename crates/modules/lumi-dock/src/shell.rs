use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::mpsc,
    thread,
};

use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, HWND, LPARAM, POINT, POINTL, RECT, WPARAM},
        Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        Graphics::Gdi::{ClientToScreen, ScreenToClient},
        Storage::EnhancedStorage::PKEY_AppUserModel_ID,
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize, DVASPECT_CONTENT, FORMATETC, IDataObject, IPersistFile, STGM_READ,
                TYMED_HGLOBAL,
            },
            Ole::*,
            SystemServices::MODIFIERKEYS_FLAGS,
            Threading::{
                OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
                QueryFullProcessImageNameW,
            },
        },
        UI::{
            Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
            Shell::{
                DragAcceptFiles, DragFinish, DragQueryFileW, DragQueryPoint, HDROP, IShellLinkW,
                PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow},
                SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, SLGP_RAWPATH, ShellExecuteExW, ShellExecuteW,
                ShellLink,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{Interface, PCWSTR, PWSTR, Result, implement, w},
};

pub(crate) fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}

pub(crate) fn target_path(target: &str) -> String {
    if target.eq_ignore_ascii_case("explorer.exe")
        && let Some(dir) = std::env::var_os("WINDIR")
    {
        return PathBuf::from(dir)
            .join("explorer.exe")
            .to_string_lossy()
            .into_owned();
    }
    target.to_owned()
}

pub(crate) fn app_label(target: &str, label: &str) -> String {
    if !label.is_empty() {
        return label.to_owned();
    }
    if target.eq_ignore_ascii_case("shell:MyComputerFolder")
        || target.eq_ignore_ascii_case("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}")
    {
        return "我的电脑".into();
    }
    if target.eq_ignore_ascii_case("shell:RecycleBinFolder")
        || target.eq_ignore_ascii_case("::{645FF040-5081-101B-9F08-00AA002F954E}")
    {
        return "回收站".into();
    }
    Path::new(target)
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or(target)
        .to_owned()
}

pub(crate) struct DropFiles {
    pub hwnd: HWND,
    pub screen: POINT,
    pub files: Vec<String>,
}

pub(crate) type DropQueue = Rc<RefCell<Vec<DropFiles>>>;

pub(crate) struct DropRegistration {
    hwnd: HWND,
    hover: Option<Rc<Cell<Option<POINT>>>>,
}

impl DropRegistration {
    pub fn new(
        hwnd: HWND,
        host: HWND,
        queue: DropQueue,
        hit_regions: Rc<RefCell<Vec<RECT>>>,
    ) -> Self {
        let hover = Rc::new(Cell::new(None));
        let target: IDropTarget = FileDropTarget {
            hwnd,
            host,
            queue,
            hit_regions,
            hover: hover.clone(),
            accepts: Cell::new(false),
        }
        .into();
        let hover = unsafe {
            OleInitialize(None)
                .and_then(|()| RegisterDragDrop(hwnd, &target).inspect_err(|_| OleUninitialize()))
        }
        .map(|()| hover)
        .inspect_err(|error| {
            eprintln!("Dock drag preview unavailable: {error}");
            unsafe { DragAcceptFiles(hwnd, true) };
        })
        .ok();
        Self { hwnd, hover }
    }

    pub fn hover(&self) -> Option<POINT> {
        self.hover.as_ref()?.get()
    }
}

impl Drop for DropRegistration {
    fn drop(&mut self) {
        unsafe {
            if self.hover.is_some() {
                let _ = RevokeDragDrop(self.hwnd);
                OleUninitialize();
            } else {
                DragAcceptFiles(self.hwnd, false);
            }
        }
    }
}

#[implement(IDropTarget)]
struct FileDropTarget {
    hwnd: HWND,
    host: HWND,
    queue: DropQueue,
    hit_regions: Rc<RefCell<Vec<RECT>>>,
    hover: Rc<Cell<Option<POINT>>>,
    accepts: Cell<bool>,
}

fn file_format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    }
}

impl FileDropTarget {
    fn set_hover(&self, point: Option<POINT>) {
        if self.hover.replace(point) != point {
            let _ = unsafe {
                PostMessageW(
                    self.host,
                    super::manager::DROP_HOVER,
                    WPARAM(self.hwnd.0 as usize),
                    LPARAM(0),
                )
            };
        }
    }

    fn accepts_point(&self, point: POINT, effect: DROPEFFECT) -> bool {
        let mut client = point;
        self.accepts.get()
            && (effect & DROPEFFECT_COPY) != DROPEFFECT_NONE
            && unsafe { ScreenToClient(self.hwnd, &mut client) }.as_bool()
            && self.hit_regions.borrow().iter().any(|r| {
                (r.left..r.right).contains(&client.x) && (r.top..r.bottom).contains(&client.y)
            })
    }
}

impl IDropTarget_Impl for FileDropTarget_Impl {
    fn DragEnter(
        &self,
        data: Option<&IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.accepts
            .set(data.is_some_and(|data| unsafe { data.QueryGetData(&file_format()).is_ok() }));
        self.DragOver(keys, point, effect)
    }

    fn DragOver(
        &self,
        _: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let screen = POINT {
            x: point.x,
            y: point.y,
        };
        let accepted = self.accepts_point(screen, unsafe { *effect });
        self.set_hover(accepted.then_some(screen));
        unsafe {
            *effect = if accepted {
                DROPEFFECT_COPY
            } else {
                DROPEFFECT_NONE
            }
        };
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        self.accepts.set(false);
        self.set_hover(None);
        Ok(())
    }

    fn Drop(
        &self,
        data: Option<&IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let screen = POINT {
            x: point.x,
            y: point.y,
        };
        let accepted = self.accepts_point(screen, unsafe { *effect });
        self.DragLeave()?;
        unsafe { *effect = DROPEFFECT_NONE };
        if let Some(data) = data.filter(|_| accepted) {
            let mut storage = unsafe { data.GetData(&file_format())? };
            let files = drop_paths(HDROP(unsafe { storage.u.hGlobal.0 }));
            unsafe { ReleaseStgMedium(&mut storage) };
            if !files.is_empty() {
                self.queue.borrow_mut().push(DropFiles {
                    hwnd: self.hwnd,
                    screen,
                    files,
                });
                let _ = unsafe {
                    PostMessageW(self.host, super::manager::DROP_FILES, WPARAM(0), LPARAM(0))
                };
                unsafe { *effect = DROPEFFECT_COPY };
            }
        }
        Ok(())
    }
}

pub(crate) fn extract_drop(hwnd: HWND, drop: HDROP) -> Option<DropFiles> {
    let mut point = POINT::default();
    unsafe {
        let _ = DragQueryPoint(drop, &mut point);
        let _ = ClientToScreen(hwnd, &mut point);
    }
    let files = drop_paths(drop);
    unsafe { DragFinish(drop) };
    (!files.is_empty()).then_some(DropFiles {
        hwnd,
        screen: point,
        files,
    })
}

fn drop_paths(drop: HDROP) -> Vec<String> {
    let mut files = Vec::new();
    unsafe {
        let count = DragQueryFileW(drop, u32::MAX, None);
        for index in 0..count {
            let len = DragQueryFileW(drop, index, None);
            if len != 0 {
                let mut name = vec![0u16; len as usize + 1];
                let copied = DragQueryFileW(drop, index, Some(&mut name));
                if copied != 0 {
                    files.push(String::from_utf16_lossy(&name[..copied as usize]));
                }
            }
        }
    }
    files
}

struct ComApartment(bool);

impl ComApartment {
    fn new() -> Self {
        Self(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

pub(crate) fn shortcut_identity(target: &str) -> Option<(Option<String>, Option<String>)> {
    if !target.to_ascii_lowercase().ends_with(".lnk") {
        return None;
    }
    let _apartment = ComApartment::new();
    let name = wide(target);
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        link.cast::<IPersistFile>()
            .ok()?
            .Load(PCWSTR(name.as_ptr()), STGM_READ)
            .ok()?;
        let mut output = [0u16; 1024];
        let path = link
            .GetPath(&mut output, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)
            .ok()
            .and_then(|()| {
                let end = output.iter().position(|&c| c == 0).unwrap_or(output.len());
                (end > 0).then(|| String::from_utf16_lossy(&output[..end]))
            });
        let id = link
            .cast::<IPropertyStore>()
            .ok()
            .and_then(|store| app_id(&store));
        Some((path, id))
    }
}

fn normalized(path: &str) -> String {
    path.trim_start_matches(r"\\?\")
        .replace('/', "\\")
        .to_lowercase()
}

#[derive(Clone)]
pub(crate) struct AppIdentity {
    names: Vec<String>,
    aumid: Option<String>,
}

impl AppIdentity {
    pub fn new(target: &str) -> Self {
        let (resolved, aumid) = shortcut_identity(target).unwrap_or_default();
        let resolved = resolved.unwrap_or_else(|| target_path(target));
        let aumid = aumid.or_else(|| {
            let (prefix, id) = resolved.split_at_checked("shell:AppsFolder\\".len())?;
            prefix
                .eq_ignore_ascii_case("shell:AppsFolder\\")
                .then(|| id.to_lowercase())
        });
        let primary = normalized(&resolved);
        let mut names = vec![primary.clone()];
        // 微信 3.x（WeChat.exe）与 4.x（Weixin.exe）的快捷方式可能并存，双向兼容匹配。
        match primary.rsplit('\\').next() {
            Some("wechat.exe") => names.push("weixin.exe".into()),
            Some("weixin.exe") => names.push("wechat.exe".into()),
            _ => {}
        }
        Self { names, aumid }
    }

    pub fn needs_aumid(&self) -> bool {
        self.aumid.is_some()
    }

    fn is_explorer(&self) -> bool {
        self.names.iter().any(|path| is_explorer_exe(path))
    }

    pub fn matches(&self, window: &RunningWindow) -> bool {
        // 同一宿主可承载多个应用，两端都有明确标识时不能降级到进程路径。
        if let (Some(expected), Some(actual)) = (&self.aumid, &window.aumid) {
            return expected == actual;
        }
        window.exe.as_ref().is_some_and(|exe| {
            self.names.iter().any(|name| {
                name == exe
                    || (!name.contains('\\') && exe.rsplit('\\').next() == Some(name.as_str()))
            })
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct RunningWindow {
    hwnd: isize,
    pid: u32,
    pub active: bool,
    exe: Option<String>,
    aumid: Option<String>,
}

#[derive(Default)]
struct Enumeration {
    active: HWND,
    need_aumid: bool,
    names: HashMap<u32, Option<String>>,
    windows: Vec<RunningWindow>,
}

fn running_windows(need_aumid: bool) -> Vec<RunningWindow> {
    let mut result = Enumeration {
        active: unsafe { GetForegroundWindow() },
        need_aumid,
        ..Default::default()
    };
    let _ = unsafe {
        EnumWindows(
            Some(collect_window),
            LPARAM((&mut result as *mut Enumeration) as isize),
        )
    };
    result.windows
}

struct Process(HANDLE);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn process_path(pid: u32) -> Option<String> {
    let handle =
        Process(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?);
    let mut buffer = [0u16; 1024];
    let mut len = buffer.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            handle.0,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut len,
        )
    }
    .ok()?;
    Some(normalized(&String::from_utf16_lossy(
        &buffer[..len as usize],
    )))
}

fn is_explorer_exe(path: &str) -> bool {
    // 路径与快捷方式目标进入 AppIdentity 和 RunningWindow 前均已由 normalized 统一格式。
    path.rsplit('\\').next() == Some("explorer.exe")
}

fn is_folder_class(class: &str) -> bool {
    class.eq_ignore_ascii_case("CabinetWClass") || class.eq_ignore_ascii_case("ExploreWClass")
}

fn is_folder_window(hwnd: HWND) -> bool {
    let mut class = [0u16; 64];
    // SAFETY: 缓冲区由当前栈帧持有。查不到类名时不猜测窗口用途。
    let len = unsafe { GetClassNameW(hwnd, &mut class) };
    len > 0
        && is_folder_class(&String::from_utf16_lossy(&class[..len as usize]))
        && has_client_area(hwnd)
}

fn has_client_area(hwnd: HWND) -> bool {
    let mut rect = RECT::default();
    // SAFETY: 仅查询窗口几何。最小化后的主窗口客户区可能为空，仍须允许正常还原。
    unsafe {
        IsIconic(hwnd).as_bool()
            || (GetClientRect(hwnd, &mut rect).is_ok()
                && rect.right > rect.left
                && rect.bottom > rect.top)
    }
}

fn app_id(properties: &IPropertyStore) -> Option<String> {
    unsafe {
        let id = properties.GetValue(&PKEY_AppUserModel_ID).ok()?;
        windows::core::BSTR::try_from(&id)
            .ok()
            .map(|id| id.to_string().to_lowercase())
            .filter(|id| !id.is_empty())
    }
}

unsafe extern "system" fn collect_window(
    hwnd: HWND,
    param: LPARAM,
) -> windows::Win32::Foundation::BOOL {
    unsafe {
        let result = &mut *(param.0 as *mut Enumeration);
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let active = hwnd == result.active;
        if !IsWindowVisible(hwnd).as_bool()
            || (style & WS_EX_TOOLWINDOW.0 != 0)
            || (!active && (style & WS_EX_APPWINDOW.0 == 0) && GetWindow(hwnd, GW_OWNER).is_ok())
        {
            return true.into();
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return true.into();
        }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid != std::process::id() && pid != 0 {
            let exe = result
                .names
                .entry(pid)
                .or_insert_with(|| process_path(pid))
                .clone();
            // Explorer 还托管任务栏、桌面和系统通知窗口。只把文件夹窗口计入
            // 运行指示、窗口菜单与点击切换，避免误操作已经显示的辅助窗。
            if exe.as_deref().is_some_and(is_explorer_exe) && !is_folder_window(hwnd) {
                return true.into();
            }
            result.windows.push(RunningWindow {
                hwnd: hwnd.0 as isize,
                pid,
                active,
                exe,
                aumid: result
                    .need_aumid
                    .then(|| {
                        let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd).ok()?;
                        app_id(&store)
                    })
                    .flatten(),
            });
        }
        true.into()
    }
}

thread_local! {
    static WINDOW_NOTICE: Cell<Option<(HWND, u32, bool)>> = const { Cell::new(None) };
}

pub(crate) struct WindowTracker {
    hook: HWINEVENTHOOK,
    requests: mpsc::Sender<bool>,
    snapshots: mpsc::Receiver<Vec<RunningWindow>>,
}

impl WindowTracker {
    pub fn new(host: HWND, notify: u32, ready: u32) -> Result<Self> {
        let (requests, pending) = mpsc::channel();
        let (completed, snapshots) = mpsc::channel();
        let host_value = host.0 as isize;
        thread::Builder::new()
            .name("dock-windows".into())
            .spawn(move || {
                let _apartment = ComApartment::new();
                while let Ok(need_aumid) = pending.recv() {
                    if completed.send(running_windows(need_aumid)).is_err() {
                        break;
                    }
                    let host = HWND(host_value as *mut _);
                    let _ = unsafe { PostMessageW(host, ready, WPARAM(0), LPARAM(0)) };
                }
            })
            .map_err(|error| {
                windows::core::Error::new(windows::Win32::Foundation::E_FAIL, error.to_string())
            })?;
        let hook = unsafe {
            SetWinEventHook(
                EVENT_OBJECT_CREATE,
                EVENT_OBJECT_HIDE,
                None,
                Some(window_event),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        if hook.is_invalid() {
            return Err(windows::core::Error::from_win32());
        }
        WINDOW_NOTICE.set(Some((host, notify, false)));
        Ok(Self {
            hook,
            requests,
            snapshots,
        })
    }

    pub fn request(&self, need_aumid: bool) -> bool {
        self.requests.send(need_aumid).is_ok()
    }

    pub fn snapshot(&self) -> Option<Vec<RunningWindow>> {
        self.snapshots.try_recv().ok()
    }

    pub fn acknowledge(&self) {
        WINDOW_NOTICE.with(|notice| {
            if let Some((host, message, _)) = notice.get() {
                notice.set(Some((host, message, false)));
            }
        });
    }
}

impl Drop for WindowTracker {
    fn drop(&mut self) {
        WINDOW_NOTICE.set(None);
        let _ = unsafe { UnhookWinEvent(self.hook) };
    }
}

unsafe extern "system" fn window_event(
    _: HWINEVENTHOOK,
    _: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if !hwnd.is_invalid() && object == OBJID_WINDOW.0 && child == 0 {
        WINDOW_NOTICE.with(|notice| {
            if let Some((host, message, false)) = notice.get()
                && unsafe { PostMessageW(host, message, WPARAM(0), LPARAM(0)) }.is_ok()
            {
                notice.set(Some((host, message, true)));
            }
        });
    }
}

pub(crate) fn launch(owner: HWND, target: &str) {
    let name = wide(&target_path(target));
    let _ = unsafe {
        ShellExecuteW(
            owner,
            w!("open"),
            PCWSTR(name.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
}

// 只给本地绝对路径的 EXE 指定工作目录。快捷方式保留自身的起始位置，
// 系统外壳、协议和网络路径沿用原有启动方式。
fn executable_directory(target: &str) -> Option<&str> {
    let path = Path::new(target);
    if !path.is_absolute()
        || !matches!(path.components().next()?, std::path::Component::Prefix(p)
            if matches!(p.kind(), std::path::Prefix::Disk(_)))
        || !path.extension()?.eq_ignore_ascii_case("exe")
        || is_explorer_exe(&normalized(target))
    {
        return None;
    }
    path.parent()?.to_str()
}

fn desktop_shell() -> Result<windows::Win32::UI::Shell::IShellDispatch2> {
    use windows::Win32::{
        System::Com::{CLSCTX_LOCAL_SERVER, IServiceProvider},
        UI::Shell::{
            IShellBrowser, IShellFolderViewDual, IShellWindows, SID_STopLevelBrowser,
            SVGIO_BACKGROUND, SWC_DESKTOP, SWFO_NEEDDISPATCH, ShellWindows,
        },
    };
    // 在启动线程的 STA 中取得当前桌面的 Shell，避免把 Lumi 的环境和权限传给启动器。
    unsafe {
        let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
        let empty = windows::core::VARIANT::default();
        let mut hwnd = 0;
        let desktop =
            windows.FindWindowSW(&empty, &empty, SWC_DESKTOP, &mut hwnd, SWFO_NEEDDISPATCH)?;
        let services: IServiceProvider = desktop.cast()?;
        let browser: IShellBrowser = services.QueryService(&SID_STopLevelBrowser)?;
        let view = browser.QueryActiveShellView()?;
        let dispatch: windows::Win32::System::Com::IDispatch =
            view.GetItemObject(SVGIO_BACKGROUND)?;
        let background: IShellFolderViewDual = dispatch.cast()?;
        background.Application()?.cast()
    }
}

fn open_app(target: &str) -> Result<()> {
    use windows::core::{BSTR, VARIANT};
    let _apartment = ComApartment::new();
    let directory = executable_directory(target);
    if let Some(dir) = directory
        && _apartment.0
        && let Ok(shell) = desktop_shell()
    {
        // 一旦提交就不再重试，避免启动器退出很快或用户取消时发生双开。
        return unsafe {
            shell.ShellExecute(
                &BSTR::from(target),
                &VARIANT::default(),
                &VARIANT::from(dir),
                &VARIANT::from("open"),
                &VARIANT::from(SW_SHOWNORMAL.0),
            )
        };
    }
    let name = wide(&target_path(target));
    let dir = directory.map(wide);
    let mut launch = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC,
        lpVerb: w!("open"),
        lpFile: PCWSTR(name.as_ptr()),
        lpDirectory: dir.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // 字符串缓冲区在同步调用返回之前保持有效。
    unsafe { ShellExecuteExW(&mut launch) }
}

pub(crate) fn launch_app(target: &str) {
    let target = target.to_owned();
    if let Err(error) = thread::Builder::new()
        .name("dock-launch".into())
        .spawn(move || match open_app(&target) {
            Ok(()) => crate::sounds::opened(),
            Err(error) => eprintln!("Unable to open Dock item: {error}"),
        })
    {
        eprintln!("Unable to start Dock launch worker: {error}");
    }
}

impl RunningWindow {
    // 快照与点击之间窗口可能已关闭。校验进程归属，避免操作复用该句柄的其他应用。
    fn current(&self) -> Option<HWND> {
        let hwnd = HWND(self.hwnd as *mut _);
        let mut pid = 0;
        // SAFETY: 只查询窗口所属进程，失效句柄返回零。
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        (pid != 0 && pid == self.pid).then_some(hwnd)
    }

    pub fn menu_title(&self, index: usize) -> Option<String> {
        let hwnd = self.current()?;
        let mut title = [0u16; 128];
        // SAFETY: 只读外部顶层窗口标题，缓冲区由当前栈帧持有。
        let n = unsafe { GetWindowTextW(hwnd, &mut title) } as usize;
        let title = String::from_utf16_lossy(&title[..n])
            .replace(['\r', '\n', '\t'], " ")
            .replace('&', "&&");
        Some(format!("{}窗口 {}  {}", if self.active { "✓ " } else { "" }, index + 1, title))
    }

    pub fn focus(&self, toggle: bool) {
        let Some(hwnd) = self.current() else { return };
        // SAFETY: 使用刚校验过的 HWND，异步恢复，避免等待目标进程。
        unsafe {
            if toggle && GetForegroundWindow() == hwnd {
                let _ = ShowWindowAsync(hwnd, SW_MINIMIZE);
            } else {
                if IsIconic(hwnd).as_bool() {
                    let _ = ShowWindowAsync(hwnd, SW_RESTORE);
                }
                if SetForegroundWindow(hwnd).as_bool() {
                    crate::sounds::opened();
                }
            }
        }
    }

    /// 唤醒最小化到系统托盘而隐藏的已有主窗口，避免重复启动新实例（如微信）。
    pub fn restore_hidden(&self) {
        let Some(hwnd) = self.current() else { return };
        // SAFETY: 已校验窗口进程归属，异步显示并置前，避免阻塞 UI 线程。
        unsafe {
            let _ = AllowSetForegroundWindow(self.pid);
            let _ = ShowWindowAsync(hwnd, SW_SHOW);
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindowAsync(hwnd, SW_RESTORE);
            }
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);
            crate::sounds::opened();
            if GetForegroundWindow() == hwnd {
                return;
            }
        }
        // 部分客户端（如 Qt 版微信 4.x）不会在同毫秒完成 SW_SHOW，放到后台短线程补做异步置前。
        let cloned = self.clone();
        let _ = thread::Builder::new()
            .name("dock-restore".into())
            .spawn(move || {
                thread::sleep(std::time::Duration::from_millis(60));
                let Some(hwnd) = cloned.current() else { return };
                unsafe {
                    let _ = AllowSetForegroundWindow(cloned.pid);
                    let _ = BringWindowToTop(hwnd);
                    let _ = SetForegroundWindow(hwnd);
                    if GetForegroundWindow() != hwnd {
                        let _ = SetWindowPos(
                            hwnd,
                            HWND_TOPMOST,
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_ASYNCWINDOWPOS,
                        );
                        let _ = SetWindowPos(
                            hwnd,
                            HWND_NOTOPMOST,
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW | SWP_ASYNCWINDOWPOS,
                        );
                        let _ = SetForegroundWindow(hwnd);
                    }
                }
            });
    }
}

/// 过滤系统托盘隐藏主窗口：要求具备标准应用窗口样式且非工具/免激活/被拥有窗口，
/// 兼容微信 4.2.x（0x86C70000，含 WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX，不含 WS_SYSMENU），
/// 排除托盘消息窗、电源消息窗和 IME 窗口。
fn is_hidden_app_window_style(style: u32, ex_style: u32, has_owner: bool) -> bool {
    !has_owner
        && (ex_style & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) == 0)
        && (style & WS_MINIMIZEBOX.0 != 0)
        && (style & (WS_CAPTION.0 | WS_SYSMENU.0 | WS_THICKFRAME.0) != 0)
}

struct HiddenSearch<'a> {
    identity: &'a AppIdentity,
    names: HashMap<u32, Option<String>>,
    found: Option<(RunningWindow, i64)>,
}

fn hidden_main_window(identity: &AppIdentity) -> Option<RunningWindow> {
    // 桌面外壳常驻 explorer.exe。没有文件夹窗口时应正常打开新的文件夹，
    // 不能把带标题和窗口边框的系统后台窗口当作最小化到托盘的主窗。
    if identity.is_explorer() {
        return None;
    }
    let mut state = HiddenSearch {
        identity,
        names: HashMap::new(),
        found: None,
    };
    let _ = unsafe {
        EnumWindows(
            Some(find_hidden_window),
            LPARAM((&mut state as *mut HiddenSearch<'_>) as isize),
        )
    };
    state.found.map(|(window, _)| window)
}

unsafe extern "system" fn find_hidden_window(
    hwnd: HWND,
    param: LPARAM,
) -> windows::Win32::Foundation::BOOL {
    unsafe {
        let state = &mut *(param.0 as *mut HiddenSearch<'_>);
        if IsWindowVisible(hwnd).as_bool() {
            return true.into();
        }
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let has_owner = GetWindow(hwnd, GW_OWNER).is_ok();
        if !is_hidden_app_window_style(style, ex_style, has_owner) {
            return true.into();
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            size_of::<u32>() as u32,
        );
        if cloaked != 0 || GetWindowTextLengthW(hwnd) <= 0 {
            return true.into();
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return true.into();
        }
        let width = i64::from(rect.right - rect.left);
        let height = i64::from(rect.bottom - rect.top);
        if width < 200 || height < 150 {
            return true.into();
        }
        let area = width * height;
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == std::process::id() {
            return true.into();
        }
        let exe = state
            .names
            .entry(pid)
            .or_insert_with(|| process_path(pid))
            .clone();
        let candidate = RunningWindow {
            hwnd: hwnd.0 as isize,
            pid,
            active: false,
            exe,
            aumid: state
                .identity
                .needs_aumid()
                .then(|| {
                    let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd).ok()?;
                    app_id(&store)
                })
                .flatten(),
        };
        if state.identity.matches(&candidate) {
            if state
                .found
                .as_ref()
                .is_none_or(|(_, best_area)| area > *best_area)
            {
                state.found = Some((candidate, area));
            }
        }
        true.into()
    }
}

pub(crate) fn activate(
    target: &str,
    identity: Option<&AppIdentity>,
    window: Option<&RunningWindow>,
) {
    if let Some(window) = window.filter(|w| {
        w.current().is_some_and(|hwnd| {
            // 用户可能已关闭最后一个文件夹，但后台枚举快照尚未刷新。
            !identity.is_some_and(AppIdentity::is_explorer)
                || (unsafe { IsWindowVisible(hwnd).as_bool() } && is_folder_window(hwnd))
        })
    }) {
        window.focus(true);
    } else if let Some(live) = identity.and_then(|id| {
        running_windows(id.needs_aumid()).into_iter().find(|w| {
            id.matches(w)
                && w.current().is_some_and(|hwnd| {
                    !id.is_explorer()
                        || (unsafe { IsWindowVisible(hwnd).as_bool() } && is_folder_window(hwnd))
                })
        })
    }) {
        live.focus(true);
    } else if let Some(hidden) = identity.and_then(hidden_main_window) {
        hidden.restore_hidden();
    } else {
        launch_app(target);
    }
}

pub(crate) fn open_location(owner: HWND, target: &str) {
    let path = shortcut_identity(target)
        .and_then(|(path, _)| path)
        .unwrap_or_else(|| target_path(target));
    if let Some(parent) = Path::new(&path)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
    {
        launch(owner, &parent.to_string_lossy());
    }
}

pub(crate) fn menu(owner: HWND, point: POINT, entries: &[(usize, &str)]) -> u32 {
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else {
        return 0;
    };
    unsafe {
        for (id, label) in entries {
            let label = wide(label);
            let _ = AppendMenuW(menu, MF_STRING, *id, PCWSTR(label.as_ptr()));
        }
        let _ = SetForegroundWindow(owner);
        let selected = TrackPopupMenuEx(
            menu,
            (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY).0,
            point.x,
            point.y,
            owner,
            None,
        )
        .0 as u32;
        let _ = DestroyMenu(menu);
        let _ = PostMessageW(owner, WM_NULL, WPARAM(0), LPARAM(0));
        selected
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinct_app_ids_take_precedence_over_shared_executable() {
        let identity = AppIdentity { names: vec!["host.exe".into()], aumid: Some("a".into()) };
        let mut window = RunningWindow {
            hwnd: 0, pid: 0, active: false, exe: Some("host.exe".into()), aumid: Some("b".into()),
        };
        assert!(!identity.matches(&window));
        window.aumid = Some("a".into());
        assert!(identity.matches(&window));
        assert!(window.menu_title(0).is_none());
    }

    #[test]
    fn shortcut_matches_running_executable_without_an_existing_com_apartment() -> Result<()> {
        let exe = std::env::current_exe().expect("test executable path");
        let path = std::env::temp_dir().join(format!("lumi-dock-{}.lnk", std::process::id()));
        let target = exe.to_string_lossy();
        let shortcut = path.to_string_lossy();
        {
            let _apartment = ComApartment::new();
            unsafe {
                let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                link.SetPath(PCWSTR(wide(&target).as_ptr()))?;
                link.cast::<IPersistFile>()?
                    .Save(PCWSTR(wide(&shortcut).as_ptr()), true)?;
            }
        }
        let identity = AppIdentity::new(&shortcut);
        std::fs::remove_file(&path).expect("remove temporary shortcut");
        assert!(identity.matches(&RunningWindow {
            hwnd: 0,
            pid: 0,
            active: false,
            exe: Some(normalized(&target)),
            aumid: None,
        }));
        Ok(())
    }

    #[test]
    fn local_executables_keep_their_parent_directory() {
        assert_eq!(
            executable_directory(r"C:\中文 应用\Launcher.EXE"),
            Some(r"C:\中文 应用")
        );
        for target in [
            "app.exe",
            "shell:AppsFolder\\Vendor.App",
            "https://example.org/app.exe",
            r"C:\Apps\Link.lnk",
            r"C:\Windows\Explorer.EXE",
            r"\\server\share\file.exe",
        ] {
            assert_eq!(executable_directory(target), None, "{target}");
        }
    }

    #[test]
    #[ignore = "需要当前用户的交互式 Explorer 桌面"]
    fn native_desktop_shell_available() {
        let _com = ComApartment::new();
        desktop_shell().unwrap();
    }

    #[test]
    fn explorer_never_restores_hidden_shell_windows() {
        for target in [
            "explorer.exe",
            r"C:\WINDOWS\Explorer.EXE",
            "C:/Windows/explorer.exe",
        ] {
            let identity = AppIdentity::new(target);
            assert!(identity.is_explorer(), "{target}");
            assert!(hidden_main_window(&identity).is_none());
        }
        assert!(!AppIdentity::new("Weixin.exe").is_explorer());
        assert!(!AppIdentity::new("MyExplorer.exe").is_explorer());
        assert!(!AppIdentity::new("shell:MyComputerFolder").is_explorer());
    }

    #[test]
    #[ignore = "需要交互式 Windows 桌面，会通过 Dock 启动路径打开一个新资源管理器窗口"]
    fn explorer_launch_opens_a_real_folder_without_restoring_shell_helpers() {
        let target = "explorer.exe";
        let identity = AppIdentity::new(target);
        // 模拟没有匹配快照时的启动分支，只接受本次新建的窗口，保留用户现有窗口。
        let existing = running_windows(false);
        let folder = || {
            running_windows(false).into_iter().find(|window| {
                identity.matches(window)
                    && !existing
                        .iter()
                        .any(|old| old.hwnd == window.hwnd && old.pid == window.pid)
            })
        };
        activate(target, Some(&identity), None);
        for _ in 0..100 {
            thread::sleep(std::time::Duration::from_millis(100));
            if let Some(hwnd) = folder().and_then(|window| window.current()) {
                let mut rect = RECT::default();
                // SAFETY: 仅确认新窗口存在实际内容区，不读取目录或改动窗口布局。
                if unsafe { GetClientRect(hwnd, &mut rect) }.is_ok()
                    && rect.right > 120
                    && rect.bottom > 0
                {
                    println!("文件夹窗口客户区 {} × {}", rect.right, rect.bottom);
                    return;
                }
            }
        }
        panic!("未检测到可见的文件夹窗口");
    }

    #[test]
    fn explorer_only_tracks_folder_windows() {
        assert!(is_folder_class("CabinetWClass"));
        assert!(is_folder_class("ExploreWClass"));
        for class in [
            "MS_WebcheckMonitor",
            "TabletPenServiceHelperClass",
            "WorkerW",
            "Shell_TrayWnd",
            "Progman",
        ] {
            assert!(!is_folder_class(class));
        }
    }

    #[test]
    fn caption_only_window_is_not_an_app_window() -> Result<()> {
        // 真实的隐藏 Win32 窗口，模拟只有标题栏的辅助窗，不显示也不激活。
        unsafe {
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("Lumi Dock window test"),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                136,
                1,
                None,
                None,
                None,
                None,
            )?;
            let caption_only = has_client_area(hwnd);
            let resized = SetWindowPos(hwnd, None, 0, 0, 640, 480, SWP_NOACTIVATE | SWP_NOZORDER);
            let normal = has_client_area(hwnd);
            DestroyWindow(hwnd)?;
            resized?;
            assert!(!caption_only && normal);
        }
        Ok(())
    }

    #[test]
    fn hidden_app_window_filter_accepts_tray_main_window_and_rejects_helpers() {
        // 标准托盘隐藏主窗口（如 Telegram 主窗）
        assert!(is_hidden_app_window_style(0x06cf_0000, 0x0000_0100, false));
        // 微信 4.2.x 托盘隐藏主窗口（不含 WS_SYSMENU，但含 WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX）
        assert!(is_hidden_app_window_style(0x86c7_0000, 0x0000_0100, false));
        // 托盘消息窗口 / 自绘标题栏辅助窗 / 电源消息窗口（缺少 WS_MINIMIZEBOX）
        assert!(!is_hidden_app_window_style(0x04c0_0000, 0x0000_0100, false));
        assert!(!is_hidden_app_window_style(0x04c0_0000, 0x0808_0120, false));
        assert!(!is_hidden_app_window_style(0x8400_0000, 0x0800_0000, false));
        // 工具窗口或被其他窗口拥有的辅助窗（如 IME）
        assert!(!is_hidden_app_window_style(0x06cf_0000, WS_EX_TOOLWINDOW.0, false));
        assert!(!is_hidden_app_window_style(0x06cf_0000, 0x0000_0100, true));
    }

    #[test]
    fn wechat_and_weixin_identities_match_each_other() {
        let legacy = AppIdentity::new(r"D:\soft\WeChat\WeChat.exe");
        let modern = AppIdentity::new(r"D:\soft\WeChat\Weixin\Weixin.exe");
        let weixin_win = RunningWindow {
            hwnd: 1,
            pid: 100,
            active: false,
            exe: Some(r"d:\soft\wechat\weixin\weixin.exe".into()),
            aumid: None,
        };
        let wechat_win = RunningWindow {
            hwnd: 2,
            pid: 101,
            active: false,
            exe: Some(r"d:\soft\wechat\wechat.exe".into()),
            aumid: None,
        };
        assert!(legacy.matches(&weixin_win));
        assert!(modern.matches(&wechat_win));
    }
}
