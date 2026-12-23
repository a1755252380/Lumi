//! 仅对桌面图标（SysListView32）执行位置避让，不注册 AppBar，不修改系统工作区，
//! 不影响窗口最大化、贴边分屏、桌面右键或任何其他系统交互。
use std::{
    collections::HashMap,
    ffi::c_void,
    mem::{size_of, zeroed},
};
use lumi_core::config::DockEdge;
use windows::{
    Win32::{
        Foundation::{BOOL, CloseHandle, HANDLE, HWND, LPARAM, POINT, RECT, WPARAM},
        Graphics::Gdi::ScreenToClient,
        System::{
            Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory},
            Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAllocEx, VirtualFreeEx},
            Threading::{OpenProcess, PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE},
        },
        UI::{
            Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON},
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

pub(super) const REFRESH: u32 = WM_APP + 127;

const LVM_GETITEMCOUNT: u32 = 0x1004;
const LVM_GETITEMRECT: u32 = 0x100E;
const LVM_GETITEMPOSITION: u32 = 0x1010;
const LVM_SETITEMPOSITION32: u32 = 0x1031;
const LVM_GETITEMSPACING: u32 = 0x1033;
const LVM_GETITEMTEXTW: u32 = 0x1073;
const LVS_AUTOARRANGE: u32 = 0x0100;
const LVIF_TEXT: u32 = 0x0001;
const LVIR_BOUNDS: i32 = 0;

const MAX_ICONS: usize = 2048;
const MAX_TEXT_CHARS: usize = 260;
const AVOID_PADDING_PX: i32 = 6;
const SEND_TIMEOUT_MS: u32 = 200;

#[repr(C)]
struct LvItemW {
    mask: u32,
    i_item: i32,
    i_sub_item: i32,
    state: u32,
    state_mask: u32,
    psz_text: *mut u16,
    cch_text_max: i32,
    i_image: i32,
    l_param: isize,
    i_indent: i32,
    i_group_id: i32,
    c_columns: u32,
    pu_columns: *mut u32,
    pi_col_fmt: *mut i32,
    i_group: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DisplacedIcon {
    original: POINT,
    placed: POINT,
}

#[derive(Debug, Clone)]
struct DesktopIcon {
    index: usize,
    key: String,
    pos: POINT,
    rect: RECT,
}

/// 仅记录并还原被本 Dock 移开的桌面图标，不修改任何系统工作区或窗口属性。
#[derive(Default)]
pub(super) struct Reservation {
    displaced: HashMap<String, DisplacedIcon>,
    last_zone: Option<(RECT, RECT, DockEdge)>,
}

struct RemoteBuffer {
    process: HANDLE,
    ptr: *mut c_void,
}

impl RemoteBuffer {
    fn new(hwnd: HWND, size: usize) -> Option<Self> {
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == 0 {
            return None;
        }
        let process = unsafe {
            OpenProcess(
                PROCESS_VM_OPERATION | PROCESS_VM_READ | PROCESS_VM_WRITE,
                false,
                pid,
            )
            .ok()?
        };
        let ptr = unsafe {
            VirtualAllocEx(
                process,
                None,
                size,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            )
        };
        if ptr.is_null() {
            let _ = unsafe { CloseHandle(process) };
            return None;
        }
        Some(Self { process, ptr })
    }

    fn write<T>(&self, offset: usize, value: &T) -> bool {
        let dst = unsafe { (self.ptr as *mut u8).add(offset) as *mut c_void };
        unsafe {
            WriteProcessMemory(
                self.process,
                dst,
                value as *const T as *const c_void,
                size_of::<T>(),
                None,
            )
            .is_ok()
        }
    }

    fn read<T: Copy>(&self, offset: usize) -> Option<T> {
        let mut out: T = unsafe { zeroed() };
        let src = unsafe { (self.ptr as *const u8).add(offset) as *const c_void };
        unsafe {
            ReadProcessMemory(
                self.process,
                src,
                &mut out as *mut T as *mut c_void,
                size_of::<T>(),
                None,
            )
            .ok()?;
        }
        Some(out)
    }

    fn read_u16_slice(&self, offset: usize, len: usize) -> Option<Vec<u16>> {
        let mut buf = vec![0u16; len];
        let src = unsafe { (self.ptr as *const u8).add(offset) as *const c_void };
        unsafe {
            ReadProcessMemory(
                self.process,
                src,
                buf.as_mut_ptr() as *mut c_void,
                len * size_of::<u16>(),
                None,
            )
            .ok()?;
        }
        Some(buf)
    }

    fn remote_ptr(&self, offset: usize) -> *mut c_void {
        unsafe { (self.ptr as *mut u8).add(offset) as *mut c_void }
    }
}

impl Drop for RemoteBuffer {
    fn drop(&mut self) {
        unsafe {
            let _ = VirtualFreeEx(self.process, self.ptr, 0, MEM_RELEASE);
            let _ = CloseHandle(self.process);
        }
    }
}

fn send_lv(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<usize> {
    let mut result = 0usize;
    let ok = unsafe {
        SendMessageTimeoutW(
            hwnd,
            msg,
            wp,
            lp,
            SMTO_ABORTIFHUNG,
            SEND_TIMEOUT_MS,
            Some(&mut result),
        )
    };
    (ok.0 != 0).then_some(result)
}

/// 查找承载桌面图标的 `SysListView32`（兼容 Win10 与 Win11 24H2/25H2）。
fn find_desktop_listview() -> Option<HWND> {
    unsafe {
        let mut def_view = HWND::default();
        if let Ok(progman) = FindWindowW(w!("Progman"), None)
            && let Ok(view) = FindWindowExW(progman, None, w!("SHELLDLL_DefView"), None)
            && !view.0.is_null()
        {
            def_view = view;
        }
        if def_view.0.is_null() {
            unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
                if let Ok(view) = unsafe { FindWindowExW(hwnd, None, w!("SHELLDLL_DefView"), None) }
                    && !view.0.is_null()
                {
                    let target = unsafe { &mut *(lparam.0 as *mut HWND) };
                    *target = view;
                    return BOOL(0);
                }
                BOOL(1)
            }
            let _ = EnumWindows(Some(enum_proc), LPARAM((&mut def_view as *mut HWND) as isize));
        }
        if def_view.0.is_null() {
            return None;
        }
        let lv = FindWindowExW(def_view, None, w!("SysListView32"), None).ok()?;
        (!lv.0.is_null()).then_some(lv)
    }
}

fn pointer_button_down() -> bool {
    unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 || GetAsyncKeyState(VK_RBUTTON.0 as i32) < 0 }
}

fn screen_rect_to_client(lv: HWND, rect: RECT) -> Option<RECT> {
    let mut tl = POINT {
        x: rect.left,
        y: rect.top,
    };
    let mut br = POINT {
        x: rect.right,
        y: rect.bottom,
    };
    unsafe {
        if !ScreenToClient(lv, &mut tl).as_bool() || !ScreenToClient(lv, &mut br).as_bool() {
            return None;
        }
    }
    Some(RECT {
        left: tl.x,
        top: tl.y,
        right: br.x,
        bottom: br.y,
    })
}

fn read_desktop_icons(lv: HWND, remote: &RemoteBuffer) -> Option<(Vec<DesktopIcon>, (i32, i32))> {
    let count = send_lv(lv, LVM_GETITEMCOUNT, WPARAM(0), LPARAM(0))? as usize;
    let count = count.min(MAX_ICONS);
    let spacing_raw = send_lv(lv, LVM_GETITEMSPACING, WPARAM(0), LPARAM(0)).unwrap_or(0) as u32;
    let spacing_x = ((spacing_raw & 0xFFFF) as i16 as i32).max(48);
    let spacing_y = (((spacing_raw >> 16) & 0xFFFF) as i16 as i32).max(64);

    let item_offset = 0usize;
    let text_offset = (size_of::<LvItemW>() + 15) & !15;
    let mut icons = Vec::with_capacity(count);
    let mut seen_names: HashMap<String, usize> = HashMap::new();

    for index in 0..count {
        let Some(_) = send_lv(
            lv,
            LVM_GETITEMPOSITION,
            WPARAM(index),
            LPARAM(remote.remote_ptr(0) as isize),
        ) else {
            continue;
        };
        let Some(pos) = remote.read::<POINT>(0) else {
            continue;
        };

        let probe_rect = RECT {
            left: LVIR_BOUNDS,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if !remote.write(0, &probe_rect) {
            continue;
        }
        let rect = if send_lv(
            lv,
            LVM_GETITEMRECT,
            WPARAM(index),
            LPARAM(remote.remote_ptr(0) as isize),
        )
        .unwrap_or(0)
            != 0
        {
            remote.read::<RECT>(0).unwrap_or(RECT {
                left: pos.x,
                top: pos.y,
                right: pos.x + spacing_x,
                bottom: pos.y + spacing_y,
            })
        } else {
            RECT {
                left: pos.x,
                top: pos.y,
                right: pos.x + spacing_x,
                bottom: pos.y + spacing_y,
            }
        };

        let lv_item = LvItemW {
            mask: LVIF_TEXT,
            i_item: index as i32,
            i_sub_item: 0,
            state: 0,
            state_mask: 0,
            psz_text: remote.remote_ptr(text_offset) as *mut u16,
            cch_text_max: MAX_TEXT_CHARS as i32,
            i_image: 0,
            l_param: 0,
            i_indent: 0,
            i_group_id: 0,
            c_columns: 0,
            pu_columns: std::ptr::null_mut(),
            pi_col_fmt: std::ptr::null_mut(),
            i_group: 0,
        };
        let name = if remote.write(item_offset, &lv_item) {
            let chars = send_lv(
                lv,
                LVM_GETITEMTEXTW,
                WPARAM(index),
                LPARAM(remote.remote_ptr(item_offset) as isize),
            )
            .unwrap_or(0)
            .min(MAX_TEXT_CHARS);
            if chars > 0 {
                remote
                    .read_u16_slice(text_offset, chars)
                    .map(|slice| {
                        let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
                        String::from_utf16_lossy(&slice[..end])
                    })
                    .unwrap_or_else(|| format!("#{index}"))
            } else {
                format!("#{index}")
            }
        } else {
            format!("#{index}")
        };
        let occurrence = seen_names.entry(name.clone()).or_insert(0);
        let key = if *occurrence == 0 {
            name
        } else {
            format!("{name}#{}", *occurrence)
        };
        *occurrence += 1;
        icons.push(DesktopIcon {
            index,
            key,
            pos,
            rect,
        });
    }
    Some((icons, (spacing_x, spacing_y)))
}

fn set_icon_position(lv: HWND, remote: &RemoteBuffer, index: usize, pos: POINT) {
    if remote.write(0, &pos) {
        let _ = send_lv(
            lv,
            LVM_SETITEMPOSITION32,
            WPARAM(index),
            LPARAM(remote.remote_ptr(0) as isize),
        );
    }
}

fn rects_intersect(a: RECT, b: RECT) -> bool {
    a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top
}

fn rect_inside(inner: RECT, outer: RECT) -> bool {
    inner.left >= outer.left
        && inner.top >= outer.top
        && inner.right <= outer.right
        && inner.bottom <= outer.bottom
}

fn shifted_rect(icon: &DesktopIcon, target_pos: POINT) -> RECT {
    let dx = target_pos.x - icon.pos.x;
    let dy = target_pos.y - icon.pos.y;
    RECT {
        left: icon.rect.left + dx,
        top: icon.rect.top + dy,
        right: icon.rect.right + dx,
        bottom: icon.rect.bottom + dy,
    }
}

fn close_to(a: POINT, b: POINT, spacing: (i32, i32)) -> bool {
    (a.x - b.x).abs() <= (spacing.0 / 2).max(16) && (a.y - b.y).abs() <= (spacing.1 / 2).max(16)
}

fn expand_rect(r: RECT, pad: i32) -> RECT {
    RECT {
        left: r.left - pad,
        top: r.top - pad,
        right: r.right + pad,
        bottom: r.bottom + pad,
    }
}

fn find_free_slot(
    icon: &DesktopIcon,
    avoid: RECT,
    work: RECT,
    edge: DockEdge,
    spacing: (i32, i32),
    occupied: &[RECT],
    skip_index: usize,
) -> Option<POINT> {
    let (sx, sy) = (spacing.0.max(1), spacing.1.max(1));
    let is_valid = |candidate: POINT| -> bool {
        let rect = shifted_rect(icon, candidate);
        if !rect_inside(rect, work) || rects_intersect(rect, avoid) {
            return false;
        }
        occupied
            .iter()
            .enumerate()
            .all(|(idx, &other)| idx == skip_index || !rects_intersect(rect, other))
    };

    // 优先沿远离 Dock 停靠边的垂直方向按网格推开，尽量保持图标原有的行或列对齐。
    let primary_dir = match edge {
        DockEdge::Bottom => (0, -1),
        DockEdge::Top => (0, 1),
        DockEdge::Left => (1, 0),
        DockEdge::Right => (-1, 0),
        DockEdge::Floating => {
            let dist_up = (icon.rect.bottom - avoid.top).max(0);
            let dist_down = (avoid.bottom - icon.rect.top).max(0);
            let dist_left = (icon.rect.right - avoid.left).max(0);
            let dist_right = (avoid.right - icon.rect.left).max(0);
            let min_d = dist_up.min(dist_down).min(dist_left).min(dist_right);
            if min_d == dist_up {
                (0, -1)
            } else if min_d == dist_down {
                (0, 1)
            } else if min_d == dist_left {
                (-1, 0)
            } else {
                (1, 0)
            }
        }
    };

    let max_steps = (((work.right - work.left) / sx).max((work.bottom - work.top) / sy)).clamp(1, 40);
    for step in 1..=max_steps {
        let candidate = POINT {
            x: icon.pos.x + primary_dir.0 * step * sx,
            y: icon.pos.y + primary_dir.1 * step * sy,
        };
        if is_valid(candidate) {
            return Some(candidate);
        }
    }

    // 若主方向已满，按由近及远的网格环搜索同屏工作区内的空闲位置。
    for radius in 1..=max_steps.min(24) {
        for gx in -radius..=radius {
            for gy in -radius..=radius {
                if gx.abs() != radius && gy.abs() != radius {
                    continue;
                }
                let candidate = POINT {
                    x: icon.pos.x + gx * sx,
                    y: icon.pos.y + gy * sy,
                };
                if is_valid(candidate) {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

fn compute_icon_avoidance(
    icons: &[DesktopIcon],
    avoid: RECT,
    work: RECT,
    edge: DockEdge,
    spacing: (i32, i32),
    displaced: &mut HashMap<String, DisplacedIcon>,
) -> Vec<(usize, POINT)> {
    let mut occupied: Vec<RECT> = icons.iter().map(|icon| icon.rect).collect();
    let mut moves = Vec::new();
    let mut restored_keys = Vec::new();
    let mut forgotten_keys = Vec::new();

    // 1. 检查先前被移开的图标：若原位已不再与 Dock 重叠且未被占用，自动归位；若用户手动拖走则不再干预。
    for (key, record) in displaced.iter() {
        let Some((idx, icon)) = icons.iter().enumerate().find(|(_, item)| &item.key == key) else {
            continue;
        };
        if !close_to(icon.pos, record.placed, spacing) {
            forgotten_keys.push(key.clone());
            continue;
        }
        let orig_rect = shifted_rect(icon, record.original);
        if !rects_intersect(orig_rect, avoid)
            && rect_inside(orig_rect, work)
            && occupied
                .iter()
                .enumerate()
                .all(|(other_idx, &other)| other_idx == idx || !rects_intersect(orig_rect, other))
        {
            occupied[idx] = orig_rect;
            moves.push((icon.index, record.original));
            restored_keys.push(key.clone());
        }
    }
    for key in restored_keys.into_iter().chain(forgotten_keys) {
        displaced.remove(&key);
    }

    // 2. 将当前与 Dock 区域重叠的同屏桌面图标移至最近空闲网格。
    for (idx, icon) in icons.iter().enumerate() {
        let current_rect = occupied[idx];
        if !rects_intersect(current_rect, work) || !rects_intersect(current_rect, avoid) {
            continue;
        }
        if let Some(target_pos) = find_free_slot(icon, avoid, work, edge, spacing, &occupied, idx) {
            occupied[idx] = shifted_rect(icon, target_pos);
            let entry = displaced.entry(icon.key.clone()).or_insert(DisplacedIcon {
                original: icon.pos,
                placed: target_pos,
            });
            entry.placed = target_pos;
            moves.push((icon.index, target_pos));
        }
    }
    moves
}

fn compute_icon_restore(
    icons: &[DesktopIcon],
    spacing: (i32, i32),
    displaced: &mut HashMap<String, DisplacedIcon>,
) -> Vec<(usize, POINT)> {
    let mut moves = Vec::new();
    let mut restored = Vec::new();
    for (key, record) in displaced.drain() {
        let Some(icon) = icons.iter().find(|item| item.key == key) else {
            continue;
        };
        // 保留当前占用快照，即使前一项归位失败，也不能把下一项移到它上面。
        let target = shifted_rect(icon, record.original);
        if close_to(icon.pos, record.placed, spacing)
            && !icons
                .iter()
                .any(|other| other.index != icon.index && rects_intersect(target, other.rect))
            && !restored.iter().any(|&rect| rects_intersect(target, rect))
        {
            restored.push(target);
            moves.push((icon.index, record.original));
        }
    }
    moves
}

impl Reservation {
    pub fn clear(&mut self) {
        self.last_zone = None;
        if self.displaced.is_empty() {
            return;
        }
        let Some(lv) = find_desktop_listview() else {
            self.displaced.clear();
            return;
        };
        let style = unsafe { GetWindowLongW(lv, GWL_STYLE) as u32 };
        if (style & LVS_AUTOARRANGE) != 0 {
            self.displaced.clear();
            return;
        }
        let buf_size = ((size_of::<LvItemW>() + 15) & !15) + MAX_TEXT_CHARS * size_of::<u16>();
        let Some(remote) = RemoteBuffer::new(lv, buf_size) else {
            self.displaced.clear();
            return;
        };
        let Some((icons, spacing)) = read_desktop_icons(lv, &remote) else {
            self.displaced.clear();
            return;
        };
        for (index, pos) in compute_icon_restore(&icons, spacing, &mut self.displaced) {
            set_icon_position(lv, &remote, index, pos);
        }
    }

    /// 仅避让与 `dock_bounds` 重叠的桌面图标，不改变系统工作区或窗口行为。
    pub fn sync(&mut self, dock_bounds: RECT, monitor_work: RECT, side: DockEdge) {
        if pointer_button_down() {
            return;
        }
        let Some(lv) = find_desktop_listview() else {
            return;
        };
        let style = unsafe { GetWindowLongW(lv, GWL_STYLE) as u32 };
        // 若用户开启了系统「自动排列图标」，不修改 Explorer 样式，直接保持现状。
        if (style & LVS_AUTOARRANGE) != 0 {
            return;
        }
        let Some(avoid_client) = screen_rect_to_client(lv, expand_rect(dock_bounds, AVOID_PADDING_PX)) else {
            return;
        };
        let Some(work_client) = screen_rect_to_client(lv, monitor_work) else {
            return;
        };
        let buf_size = ((size_of::<LvItemW>() + 15) & !15) + MAX_TEXT_CHARS * size_of::<u16>();
        let Some(remote) = RemoteBuffer::new(lv, buf_size) else {
            return;
        };
        let Some((icons, spacing)) = read_desktop_icons(lv, &remote) else {
            return;
        };
        let moves = compute_icon_avoidance(
            &icons,
            avoid_client,
            work_client,
            side,
            spacing,
            &mut self.displaced,
        );
        for (index, pos) in moves {
            set_icon_position(lv, &remote, index, pos);
        }
        self.last_zone = Some((dock_bounds, monitor_work, side));
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        self.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn icon(index: usize, key: &str, x: i32, y: i32) -> DesktopIcon {
        DesktopIcon {
            index,
            key: key.into(),
            pos: POINT { x, y },
            rect: RECT {
                left: x,
                top: y,
                right: x + 76,
                bottom: y + 96,
            },
        }
    }

    #[test]
    fn only_overlapping_icons_move_away_from_dock_without_collisions() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1032,
        };
        let dock_bottom = RECT {
            left: 600,
            top: 940,
            right: 1320,
            bottom: 1026,
        };
        let icons = vec![
            icon(0, "safe.lnk", 40, 40),
            icon(1, "blocked.lnk", 640, 930),
            icon(2, "above_blocked.lnk", 640, 830),
        ];
        let mut displaced = HashMap::new();
        let moves = compute_icon_avoidance(
            &icons,
            dock_bottom,
            work,
            DockEdge::Bottom,
            (80, 100),
            &mut displaced,
        );
        // 仅重叠图标被移动；safe.lnk 和 above_blocked.lnk 保持原位，且新位置跳过已占用的 (640, 830)。
        assert_eq!(moves, vec![(1, POINT { x: 640, y: 730 })]);
        assert_eq!(displaced["blocked.lnk"].original, POINT { x: 640, y: 930 });
        assert_eq!(displaced["blocked.lnk"].placed, POINT { x: 640, y: 730 });
    }

    #[test]
    fn restore_skips_an_original_slot_taken_by_another_icon() {
        let mut displaced = HashMap::from([(
            "auto".into(),
            DisplacedIcon {
                original: POINT { x: 640, y: 930 },
                placed: POINT { x: 640, y: 730 },
            },
        )]);
        let icons = [icon(0, "auto", 640, 730), icon(1, "new", 650, 930)];
        assert!(compute_icon_restore(&icons, (80, 100), &mut displaced).is_empty());
    }

    #[test]
    fn restore_returns_displaced_icon_but_respects_manual_user_drag() {
        let mut displaced = HashMap::new();
        displaced.insert(
            "auto.lnk".into(),
            DisplacedIcon {
                original: POINT { x: 640, y: 930 },
                placed: POINT { x: 640, y: 730 },
            },
        );
        displaced.insert(
            "dragged.lnk".into(),
            DisplacedIcon {
                original: POINT { x: 720, y: 930 },
                placed: POINT { x: 720, y: 730 },
            },
        );
        let icons = vec![
            icon(0, "auto.lnk", 640, 730),
            icon(1, "dragged.lnk", 200, 200),
        ];
        let moves = compute_icon_restore(&icons, (80, 100), &mut displaced);
        assert_eq!(moves, vec![(0, POINT { x: 640, y: 930 })]);
        assert!(displaced.is_empty());
    }
}
