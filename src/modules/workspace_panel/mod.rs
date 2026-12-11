pub(super) mod drop;
mod paint;

use std::{
    cell::RefCell,
    os::windows::ffi::OsStrExt,
    path::PathBuf,
    time::{Duration, Instant},
};

use lumi_core::{
    config::AppConfig,
    event::{LumiEvent, ClipboardPreview, WorkspaceOperation, WorkspacePreview},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{DataExchange::*, LibraryLoader::GetModuleHandleW, Ole::*},
        UI::{
            HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, Shell::ShellExecuteW,
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, Result, w},
};

use crate::{
    host::EventSink,
    providers::clipboard::{self, History},
    runtime::{FeatureModule, ModuleAction, RuntimeContext},
};

const WIDTH: i32 = 400;
const HEIGHT: i32 = 324;
const ROW_TOP: i32 = 52;
const ROW_HEIGHT: i32 = 44;
const VISIBLE_ROWS: usize = 5;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Shelf,
    Clipboard,
}

#[derive(Default)]
pub struct WorkspacePanel {
    window: Option<Panel>,
}

impl FeatureModule for WorkspacePanel {
    fn id(&self) -> &'static str {
        "workspace_panel"
    }

    fn on_config(&mut self, config: &AppConfig, _: Option<&AppConfig>, ctx: &mut RuntimeContext<'_>) {
        if config.clipboard.enabled && self.window.is_none() {
            self.window = Panel::new(Some(ctx.events.clone()))
                .map_err(|error| eprintln!("Unable to initialize workspace panel: {error}"))
                .ok();
        }
        if let Some(panel) = &self.window {
            panel.set_clipboard(config.clipboard.enabled);
        }
    }

    fn on_action(&mut self, action: &ModuleAction, ctx: &mut RuntimeContext<'_>) -> bool {
        if let ModuleAction::Workspace(action) = action {
            if let Some(panel) = &self.window {
                let current = panel.state.borrow().revision;
                if action.revision == current {
                    activate_preview(panel.hwnd, &action.operation);
                }
            }
            return true;
        }
        let ModuleAction::Command {
            target: "workspace_panel",
            name,
        } = action
        else {
            return false;
        };
        let (command, theme) = name.split_once(':').unwrap_or((name, ""));
        let page = match command {
            "shelf" => Page::Shelf,
            "clipboard" => Page::Clipboard,
            _ => return false,
        };
        let result = (|| -> Result<()> {
            if self.window.is_none() {
                self.window = Some(Panel::new(Some(ctx.events.clone()))?);
            }
            if let Some(panel) = &self.window {
                panel.set_clipboard(ctx.config.clipboard.enabled);
                panel.show(page, theme == "light")?;
            }
            Ok(())
        })();
        if let Err(error) = result {
            eprintln!("Unable to open workspace panel: {error}");
        }
        true
    }

    fn on_event(&mut self, event: &LumiEvent, ctx: &mut RuntimeContext<'_>) {
        let LumiEvent::IslandFilesDropped(paths) = event else { return };
        if self.window.is_none() {
            match Panel::new(Some(ctx.events.clone())) {
                Ok(panel) => {
                    panel.set_clipboard(ctx.config.clipboard.enabled);
                    self.window = Some(panel);
                }
                Err(error) => {
                    eprintln!("Unable to collect files on the workspace shelf: {error}");
                    return;
                }
            }
        }
        if let Some(panel) = &self.window {
            change(panel.hwnd, |state| state.collect_files(paths.iter().cloned(), true));
        }
    }
}

#[derive(Default)]
struct State {
    history: History,
    enabled: bool,
    listening: bool,
    clipboard_sequence: u32,
    retry_clipboard: u8,
    files: Vec<PathBuf>,
    page: Page,
    light: bool,
    locked: bool,
    drop_active: bool,
    dragging: bool,
    hide_after: Option<Instant>,
    offset: usize,
    hover: Option<Hit>,
    pressed: Option<(Hit, POINT)>,
    focus_row: Option<usize>,
    status: &'static str,
    events: Option<EventSink>,
    revision: u64,
}

impl State {
    fn publish_preview(&mut self) {
        self.publish(false);
    }

    fn collect_files(&mut self, paths: impl DoubleEndedIterator<Item = PathBuf>, from_island: bool) {
        for path in paths.rev() {
            self.files.retain(|item| *item != path);
            self.files.insert(0, path);
        }
        if from_island {
            self.page = Page::Shelf;
        }
        self.offset = 0;
        self.focus_row = None;
        self.status = "已收集";
        self.publish(from_island);
    }

    fn publish(&mut self, from_island: bool) {
        self.revision = self.revision.wrapping_add(1);
        let Some(events) = &self.events else { return };
        let files = self.files.iter().take(5)
            .map(|file| file.file_name().unwrap_or(file.as_os_str()).to_string_lossy().into_owned()).collect();
        let clipboard = if self.enabled {
            (0..5).filter_map(|row| self.history_index(row))
                .map(|index| {
                    let entry = &self.history.entries[index];
                    ClipboardPreview {
                        text: entry.text.chars().take(160).map(|ch| if ch.is_control() { ' ' } else { ch }).collect(),
                        pinned: entry.pinned,
                        copied_at: entry.copied_at,
                    }
                }).collect()
        } else {
            Vec::new()
        };
        let preview = WorkspacePreview {
            revision: self.revision, files, clipboard, clipboard_enabled: self.enabled,
            clipboard_has_unpinned: self.enabled && self.history.entries.iter().any(|entry| !entry.pinned),
        };
        events.send(if from_island {
            LumiEvent::IslandShelfFilled(preview)
        } else {
            LumiEvent::WorkspaceUpdated(preview)
        });
    }

    fn count(&self) -> usize {
        match self.page {
            Page::Shelf => self.files.len(),
            Page::Clipboard if self.enabled => self.history.entries.len(),
            Page::Clipboard => 0,
        }
    }

    fn history_index(&self, row: usize) -> Option<usize> {
        let entries = &self.history.entries;
        entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.pinned)
            .chain(
                entries
                    .iter()
                    .enumerate()
                    .filter(|(_, entry)| !entry.pinned),
            )
            .nth(row)
            .map(|(index, _)| index)
    }

    fn scroll(&mut self, delta: i32) {
        self.offset = self
            .offset
            .saturating_add_signed(delta as isize)
            .min(self.count().saturating_sub(VISIBLE_ROWS));
        self.hover = None;
    }

    fn save_history(&mut self, success: &'static str) {
        self.status = if self.history.save() {
            success
        } else {
            "无法保存剪贴板历史"
        };
        self.publish_preview();
    }
}

struct Panel {
    hwnd: HWND,
    state: Box<RefCell<State>>,
    ole: bool,
}

impl Panel {
    fn new(events: Option<EventSink>) -> Result<Self> {
        unsafe {
            let instance = HINSTANCE(GetModuleHandleW(None)?.0);
            let class = w!("Lumi.WorkspacePanel");
            if RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: class,
                ..Default::default()
            }) == 0
            {
                let error = windows::core::Error::from_win32();
                if error.code() != ERROR_CLASS_ALREADY_EXISTS.to_hresult() {
                    return Err(error);
                }
            }
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                class,
                w!("待办与置物"),
                WS_POPUP | WS_BORDER,
                0,
                0,
                WIDTH,
                HEIGHT,
                None,
                None,
                instance,
                None,
            )?;
            let mut panel = Self {
                hwnd,
                state: Box::new(RefCell::new(State { events, ..State::default() })),
                ole: false,
            };
            SetWindowLongPtrW(
                hwnd,
                GWLP_USERDATA,
                (&*panel.state as *const RefCell<State>) as isize,
            );
            if OleInitialize(None).is_ok() {
                let target: IDropTarget = drop::Target(hwnd).into();
                panel.ole = RegisterDragDrop(hwnd, &target).is_ok();
                if !panel.ole {
                    OleUninitialize();
                }
            }
            Ok(panel)
        }
    }

    fn set_clipboard(&self, enabled: bool) {
        let mut state = self.state.borrow_mut();
        if state.enabled == enabled && state.listening == enabled {
            return;
        }
        state.enabled = enabled;
        state.retry_clipboard = 0;
        state.offset = 0;
        state.focus_row = None;
        state.status = "";
        if enabled {
            state.history = History::load();
            state.clipboard_sequence = unsafe { GetClipboardSequenceNumber() };
            state.listening = unsafe { AddClipboardFormatListener(self.hwnd) }.is_ok();
            if !state.listening {
                state.status = "无法监听剪贴板";
            }
        } else {
            let _ = unsafe { RemoveClipboardFormatListener(self.hwnd) };
            state.listening = false;
            state.history = History::default();
        }
        state.publish_preview();
        invalidate(self.hwnd);
    }

    fn show(&self, page: Page, light: bool) -> Result<()> {
        let already_visible = unsafe { IsWindowVisible(self.hwnd).as_bool() };
        change(self.hwnd, |state| {
            state.page = page;
            state.light = light;
            state.offset = 0;
            state.focus_row = None;
            state.hover = None;
            state.hide_after = Some(Instant::now() + Duration::from_millis(950));
            state.status = if page == Page::Shelf && !self.ole {
                "无法启用文件拖放"
            } else {
                ""
            };
        });
        unsafe {
            if !already_visible {
                let mut point = POINT::default();
                GetCursorPos(&mut point)?;
                let mut monitor = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                let _ = GetMonitorInfoW(
                    MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST),
                    &mut monitor,
                );
                let area = monitor.rcWork;
                SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    point.x,
                    point.y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE,
                )?;
                let width = scale(self.hwnd, WIDTH) + 2;
                let height = scale(self.hwnd, HEIGHT) + 2;
                let x = (point.x - width / 2).clamp(area.left, (area.right - width).max(area.left));
                let below = point.y + scale(self.hwnd, 12);
                let y = if below + height <= area.bottom {
                    below
                } else {
                    point.y - height - scale(self.hwnd, 12)
                };
                SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    x,
                    y.max(area.top),
                    width,
                    height,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                )?;
            }
            SetTimer(self.hwnd, 1, 80, None);
        }
        Ok(())
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        unsafe {
            let _ = RemoveClipboardFormatListener(self.hwnd);
            if self.ole {
                let _ = RevokeDragDrop(self.hwnd);
            }
            let _ = DestroyWindow(self.hwnd);
            if self.ole {
                OleUninitialize();
            }
        }
    }
}

fn scale(hwnd: HWND, value: i32) -> i32 {
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as i32;
    (value * dpi + 48) / 96
}

fn with_state<T>(hwnd: HWND, f: impl FnOnce(&mut State) -> T) -> Option<T> {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const RefCell<State>;
    let mut state = unsafe { ptr.as_ref()? }.try_borrow_mut().ok()?;
    Some(f(&mut state))
}

fn change(hwnd: HWND, f: impl FnOnce(&mut State)) {
    with_state(hwnd, f);
    invalidate(hwnd);
}

fn invalidate(hwnd: HWND) {
    let _ = unsafe { InvalidateRect(hwnd, None, false) };
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    Tab(Page),
    Lock,
    Close,
    Row(usize),
    Locate(usize),
    Remove(usize),
    Pin(usize),
}

fn hit(state: &State, point: POINT) -> Option<Hit> {
    let POINT { x, y } = point;
    if (8..44).contains(&y) {
        return match x {
            12..=103 => Some(Hit::Tab(Page::Shelf)),
            104..=195 => Some(Hit::Tab(Page::Clipboard)),
            268..=355 => Some(Hit::Lock),
            360..=391 => Some(Hit::Close),
            _ => None,
        };
    }
    if !(ROW_TOP..ROW_TOP + ROW_HEIGHT * VISIBLE_ROWS as i32).contains(&y)
        || !(12..388).contains(&x)
    {
        return None;
    }
    let row = state.offset + ((y - ROW_TOP) / ROW_HEIGHT) as usize;
    if row >= state.count() {
        return None;
    }
    match (state.page, x) {
        (Page::Shelf, 284..=335) => Some(Hit::Locate(row)),
        (Page::Shelf, 336..=387) => Some(Hit::Remove(row)),
        (Page::Clipboard, 320..=387) => Some(Hit::Pin(row)),
        _ => Some(Hit::Row(row)),
    }
}

fn hide(hwnd: HWND) {
    change(hwnd, |state| {
        state.locked = false;
        state.hover = None;
        state.pressed = None;
        state.hide_after = None;
    });
    unsafe {
        let _ = KillTimer(hwnd, 1);
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

fn activate(hwnd: HWND, hit: Hit) {
    match hit {
        Hit::Close => hide(hwnd),
        Hit::Tab(page) => change(hwnd, |state| {
            if state.page != page {
                state.page = page;
                state.status = "";
                state.offset = 0;
                state.focus_row = None;
            }
        }),
        Hit::Lock => change(hwnd, |state| {
            state.locked = !state.locked;
            state.hide_after = Some(Instant::now() + Duration::from_millis(350));
        }),
        Hit::Remove(row) => change(hwnd, |state| {
            if row < state.files.len() {
                state.files.remove(row);
                state.focus_row = None;
                state.scroll(0);
                state.status = "已移除记录";
                state.publish_preview();
            }
        }),
        Hit::Pin(row) => change(hwnd, |state| {
            if let Some(index) = state.history_index(row) {
                let pinned = !state.history.entries[index].pinned;
                state.history.entries[index].pinned = pinned;
                if !pinned {
                    let entry = state.history.entries.remove(index);
                    state.history.entries.insert(0, entry);
                }
                state.history.prune();
                state.offset = 0;
                state.focus_row = None;
                state.save_history(if pinned {
                    "已固定"
                } else {
                    "已取消固定"
                });
            }
        }),
        Hit::Row(row) | Hit::Locate(row) => {
            if with_state(hwnd, |state| state.page) == Some(Page::Shelf) {
                open_file(hwnd, row, matches!(hit, Hit::Locate(_)));
            } else {
                copy_text(hwnd, row);
            }
        }
    }
}

fn open_file(hwnd: HWND, row: usize, locate: bool) {
    let Some(file) = with_state(hwnd, |state| state.files.get(row).cloned()).flatten() else { return };
    let success = if locate {
        drop::locate(&file).is_ok()
    } else {
        let wide: Vec<_> = file.as_os_str().encode_wide().chain([0]).collect();
        (unsafe { ShellExecuteW(hwnd, w!("open"), PCWSTR(wide.as_ptr()), None, None, SW_SHOWNORMAL) }.0 as isize) > 32
    };
    change(hwnd, |state| {
        state.status = if success { "" } else { "无法访问原文件" };
    });
}

fn copy_text(hwnd: HWND, row: usize) {
    let text = with_state(hwnd, |state| {
        state.enabled.then(|| state.history_index(row)).flatten()
            .map(|index| state.history.entries[index].text.clone())
    }).flatten();
    if let Some(text) = text {
        let success = clipboard::copy(hwnd, &text).is_ok();
        change(hwnd, |state| {
            state.status = if success { "已复制" } else { "剪贴板正忙，请重试" };
        });
    }
}

fn activate_preview(hwnd: HWND, operation: &WorkspaceOperation) {
    match *operation {
        WorkspaceOperation::OpenFile(row) => open_file(hwnd, row, false),
        WorkspaceOperation::RemoveFile(row) => activate(hwnd, Hit::Remove(row)),
        WorkspaceOperation::CopyText(row) => copy_text(hwnd, row),
        WorkspaceOperation::PinText(row) => activate(hwnd, Hit::Pin(row)),
        WorkspaceOperation::RemoveText(row) => change(hwnd, |state| {
            if let Some(index) = state.history_index(row) {
                state.history.entries.remove(index);
                state.focus_row = None;
                state.scroll(0);
                state.save_history("已删除");
            }
        }),
        WorkspaceOperation::ClearShelf => change(hwnd, |state| {
            state.files.clear();
            state.focus_row = None;
            state.scroll(0);
            state.publish_preview();
        }),
        WorkspaceOperation::ClearClipboard => change(hwnd, |state| {
            state.history.entries.retain(|entry| entry.pinned);
            state.focus_row = None;
            state.scroll(0);
            state.save_history("已清空未固定记录");
        }),
    }
}

fn clipboard_update(hwnd: HWND, attempts: u8) {
    let sequence = unsafe { GetClipboardSequenceNumber() };
    if with_state(hwnd, |state| {
        state.enabled && state.clipboard_sequence != sequence
    }) != Some(true)
    {
        return;
    }
    let result = clipboard::read(hwnd);
    change(hwnd, |state| match result {
        Ok((sequence, text)) => {
            state.clipboard_sequence = sequence;
            state.retry_clipboard = 0;
            if let Some(text) = text
                && state.history.record(text)
            {
                state.focus_row = None;
                state.hover = None;
                state.pressed = None;
                state.save_history("");
            }
        }
        Err(_) if attempts > 0 => {
            state.retry_clipboard = attempts;
            unsafe { SetTimer(hwnd, 2, 40, None) };
        }
        Err(_) => state.retry_clipboard = 0,
    });
}

fn local_point(hwnd: HWND, lp: LPARAM) -> POINT {
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as i32;
    POINT {
        x: (lp.0 as i16 as i32) * 96 / dpi,
        y: ((lp.0 >> 16) as i16 as i32) * 96 / dpi,
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => paint::draw(hwnd),
        WM_DPICHANGED => {
            let bounds = unsafe { &*(lp.0 as *const RECT) };
            let _ = unsafe {
                SetWindowPos(
                    hwnd,
                    None,
                    bounds.left,
                    bounds.top,
                    bounds.right - bounds.left,
                    bounds.bottom - bounds.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                )
            };
            invalidate(hwnd);
        }
        WM_CLOSE => hide(hwnd),
        WM_CLIPBOARDUPDATE => clipboard_update(hwnd, 5),
        WM_TIMER if wp.0 == 2 => {
            let _ = unsafe { KillTimer(hwnd, 2) };
            let retry = with_state(hwnd, |state| state.retry_clipboard).unwrap_or(0);
            if retry > 0 {
                clipboard_update(hwnd, retry - 1);
            }
        }
        WM_TIMER if wp.0 == 1 => {
            let mut point = POINT::default();
            let mut bounds = RECT::default();
            if unsafe {
                GetCursorPos(&mut point).is_ok() && GetWindowRect(hwnd, &mut bounds).is_ok()
            } {
                let (close, repaint) = with_state(hwnd, |state| {
                    if unsafe { PtInRect(&bounds, point) }.as_bool() {
                        state.hide_after = Some(Instant::now() + Duration::from_millis(280));
                        return (false, false);
                    }
                    let repaint = state.hover.take().is_some();
                    let close = !state.locked
                        && !state.drop_active
                        && !state.dragging
                        && state.pressed.is_none()
                        && state
                            .hide_after
                            .is_some_and(|deadline| deadline <= Instant::now());
                    (close, repaint)
                })
                .unwrap_or_default();
                if close {
                    hide(hwnd);
                } else if repaint {
                    invalidate(hwnd);
                }
            }
        }
        WM_LBUTTONDOWN => {
            let point = local_point(hwnd, lp);
            change(hwnd, |state| {
                state.focus_row = None;
                state.pressed = hit(state, point).map(|hit| (hit, point));
            });
            let _ = unsafe { SetCapture(hwnd) };
        }
        WM_LBUTTONUP => {
            let point = local_point(hwnd, lp);
            let pressed = with_state(hwnd, |state| {
                state
                    .pressed
                    .take()
                    .filter(|(target, _)| hit(state, point) == Some(*target))
            })
            .flatten();
            let _ = unsafe { ReleaseCapture() };
            if let Some((hit, _)) = pressed {
                activate(hwnd, hit);
            }
        }
        WM_CAPTURECHANGED => change(hwnd, |state| state.pressed = None),
        WM_MOUSEMOVE => {
            let point = local_point(hwnd, lp);
            let drag = with_state(hwnd, |state| {
                state.hover = hit(state, point);
                if let Some((Hit::Row(row), start)) = state.pressed
                    && state.page == Page::Shelf
                    && ((point.x - start.x).abs() >= 6 || (point.y - start.y).abs() >= 6)
                {
                    state.pressed = None;
                    state.dragging = true;
                    return state.files.get(row).cloned();
                }
                None
            })
            .flatten();
            if let Some(path) = drag {
                let _ = unsafe { ReleaseCapture() };
                let result = drop::drag_file(&path);
                change(hwnd, |state| {
                    state.dragging = false;
                    state.status = if result.is_ok() {
                        ""
                    } else {
                        "无法拖出原文件"
                    };
                });
            } else {
                invalidate(hwnd);
            }
        }
        WM_MOUSEWHEEL => change(hwnd, |state| {
            state.scroll(-((wp.0 >> 16) as i16 as i32).signum())
        }),
        WM_KEYDOWN => match VIRTUAL_KEY(wp.0 as u16) {
            VK_ESCAPE => hide(hwnd),
            VK_UP | VK_DOWN => change(hwnd, |state| {
                if state.count() > 0 {
                    let step = if wp.0 as u16 == VK_UP.0 { -1 } else { 1 };
                    let row = state
                        .focus_row
                        .map_or(state.offset, |row| row.saturating_add_signed(step))
                        .min(state.count() - 1);
                    state.focus_row = Some(row);
                    if row < state.offset {
                        state.offset = row;
                    } else if row >= state.offset + VISIBLE_ROWS {
                        state.offset = row + 1 - VISIBLE_ROWS;
                    }
                }
            }),
            VK_RETURN => {
                if let Some(row) = with_state(hwnd, |state| state.focus_row).flatten() {
                    activate(hwnd, Hit::Row(row));
                }
            }
            _ => {}
        },
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}
