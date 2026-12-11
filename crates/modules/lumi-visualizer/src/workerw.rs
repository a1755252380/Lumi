use windows::{
    Win32::{
        Foundation::{BOOL, HWND, LPARAM, POINT, RECT, WPARAM},
        Graphics::Gdi::ScreenToClient,
        UI::WindowsAndMessaging::{
            EnumWindows, FindWindowExW, FindWindowW, GA_PARENT, GW_HWNDPREV, GWL_EXSTYLE,
            GWL_STYLE, GetAncestor, GetShellWindow, GetWindow, GetWindowLongPtrW, GetWindowRect,
            GetWindowThreadProcessId, HWND_BOTTOM,
            SMTO_ABORTIFHUNG, SMTO_BLOCK, SWP_FRAMECHANGED, SWP_NOACTIVATE,
            SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SendMessageTimeoutW,
            SetParent, SetWindowLongPtrW, SetWindowPos, WS_CHILD, WS_EX_TOPMOST, WS_POPUP,
        },
    },
    core::{Error, Result, w},
};

const SPAWN_WORKERW: u32 = 0x052C;

pub fn find_workerw() -> Option<HWND> {
    unsafe {
        let progman = FindWindowW(w!("Progman"), None).ok()?;
        let mut shell_pid = 0;
        GetWindowThreadProcessId(progman, Some(&mut shell_pid));
        if shell_pid == 0 {
            return None;
        }
        let _ = SendMessageTimeoutW(
            progman,
            SPAWN_WORKERW,
            WPARAM(0x0D),
            LPARAM(1),
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            500,
            None,
        );

        // On the raised desktop the icon view and wallpaper WorkerW are siblings.
        if let Ok(icons) = FindWindowExW(progman, None, w!("SHELLDLL_DefView"), None)
            && let Ok(worker) = FindWindowExW(progman, icons, w!("WorkerW"), None)
            && belongs_to_shell(worker, shell_pid)
        {
            return Some(worker);
        }

        let mut search = Search {
            shell_pid,
            worker: None,
        };
        let _ = EnumWindows(
            Some(find_behind_icons),
            LPARAM((&mut search as *mut Search) as isize),
        );
        search.worker
    }
}

struct Search {
    shell_pid: u32,
    worker: Option<HWND>,
}

fn belongs_to_shell(window: HWND, shell_pid: u32) -> bool {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    pid == shell_pid
}

unsafe extern "system" fn find_behind_icons(window: HWND, context: LPARAM) -> BOOL {
    let search = unsafe { &mut *(context.0 as *mut Search) };
    unsafe {
        if belongs_to_shell(window, search.shell_pid)
            && FindWindowExW(window, None, w!("SHELLDLL_DefView"), None).is_ok()
            && let Ok(worker) = FindWindowExW(None, window, w!("WorkerW"), None)
            && belongs_to_shell(worker, search.shell_pid)
        {
            search.worker = Some(worker);
            return BOOL(0);
        }
    }
    BOOL(1)
}

/// Positions a spectrum HWND using physical screen coordinates in either window mode.
pub fn set_desktop_bounds(hwnd: HWND, bounds: RECT, mounted: bool) -> Result<()> {
    let mut current = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut current)? };
    if current == bounds {
        return Ok(());
    }
    let mut origin = POINT {
        x: bounds.left,
        y: bounds.top,
    };
    if mounted {
        let parent = unsafe { GetAncestor(hwnd, GA_PARENT) };
        if parent.is_invalid() || !unsafe { ScreenToClient(parent, &mut origin) }.as_bool() {
            return Err(Error::from_win32());
        }
    }
    unsafe {
        SetWindowPos(
            hwnd,
            None,
            origin.x,
            origin.y,
            bounds.right - bounds.left,
            bounds.bottom - bounds.top,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        )
    }
}

/// Keeps the spectrum below applications and lets the editor receive input above the shell.
pub fn attach_to_desktop(hwnd: HWND, editing: bool) -> Result<()> {
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let popup = (style & !WS_CHILD.0) | WS_POPUP.0;
        let mut flags = SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOMOVE | SWP_NOSIZE;
        let mut bounds = RECT::default();
        if style != popup {
            if style & WS_CHILD.0 != 0 {
                GetWindowRect(hwnd, &mut bounds)?;
                let _ = SetParent(hwnd, None);
                flags &= !SWP_NOMOVE;
            }
            SetWindowLongPtrW(hwnd, GWL_STYLE, popup as isize);
            flags |= SWP_FRAMECHANGED;
        }
        let mut after = HWND_BOTTOM;
        if editing {
            let shell = GetShellWindow();
            if !shell.is_invalid() && let Ok(previous) = GetWindow(shell, GW_HWNDPREV) {
                if previous == hwnd {
                    flags |= SWP_NOZORDER;
                } else if GetWindowLongPtrW(previous, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 == 0 {
                    after = previous;
                }
            }
        }
        SetWindowPos(hwnd, after, bounds.left, bounds.top, 0, 0, flags)
    }
}
