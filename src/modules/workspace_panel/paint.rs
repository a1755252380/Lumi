use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, RECT},
        Graphics::Gdi::*,
    },
    core::w,
};

use super::{
    HEIGHT, Hit, Page, ROW_HEIGHT, ROW_TOP, State, VISIBLE_ROWS, WIDTH, scale, with_state,
};

struct Palette {
    background: COLORREF,
    surface: COLORREF,
    line: COLORREF,
    ink: COLORREF,
    muted: COLORREF,
    accent: COLORREF,
}

fn color(r: u32, g: u32, b: u32) -> COLORREF {
    COLORREF(r | (g << 8) | (b << 16))
}

impl Palette {
    fn new(light: bool) -> Self {
        if light {
            Self {
                background: color(249, 249, 250),
                surface: color(233, 234, 238),
                line: color(224, 225, 230),
                ink: color(29, 30, 35),
                muted: color(87, 89, 98),
                accent: color(36, 85, 154),
            }
        } else {
            Self {
                background: color(30, 31, 35),
                surface: color(43, 45, 51),
                line: color(56, 58, 65),
                ink: color(239, 240, 244),
                muted: color(175, 178, 190),
                accent: color(158, 198, 255),
            }
        }
    }
}

struct Painter {
    hwnd: HWND,
    dc: HDC,
    palette: Palette,
}

impl Painter {
    fn rect(&self, [left, top, right, bottom]: [i32; 4]) -> RECT {
        RECT {
            left: scale(self.hwnd, left),
            top: scale(self.hwnd, top),
            right: scale(self.hwnd, right),
            bottom: scale(self.hwnd, bottom),
        }
    }

    fn fill(&self, bounds: [i32; 4], color: COLORREF) {
        self.fill_pixels(self.rect(bounds), color);
    }

    fn fill_pixels(&self, bounds: RECT, color: COLORREF) {
        unsafe {
            let brush = CreateSolidBrush(color);
            FillRect(self.dc, &bounds, brush);
            let _ = DeleteObject(brush);
        }
    }

    fn text(&self, text: &str, bounds: [i32; 4], color: COLORREF, alignment: DRAW_TEXT_FORMAT) {
        let mut text: Vec<_> = text.encode_utf16().collect();
        let mut bounds = self.rect(bounds);
        unsafe {
            SetTextColor(self.dc, color);
            DrawTextW(
                self.dc,
                &mut text,
                &mut bounds,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX | alignment,
            );
        }
    }

    fn button(&self, text: &str, bounds: [i32; 4], hovered: bool, active: bool) {
        if hovered || active {
            self.fill(bounds, self.palette.surface);
        }
        let ink = if active {
            self.palette.accent
        } else {
            self.palette.muted
        };
        self.text(text, bounds, ink, DT_CENTER);
    }

    fn content(&self, state: &State) {
        let p = &self.palette;
        for (page, title, left) in [
            (Page::Shelf, "文件置物架", 12),
            (Page::Clipboard, "文字剪贴板", 104),
        ] {
            self.button(
                title,
                [left, 8, left + 92, 44],
                state.hover == Some(Hit::Tab(page)),
                state.page == page,
            );
        }
        self.button(
            if state.locked {
                "已保持展开"
            } else {
                "保持展开"
            },
            [268, 8, 356, 44],
            state.hover == Some(Hit::Lock),
            state.locked,
        );
        self.button(
            "×",
            [360, 8, 392, 44],
            state.hover == Some(Hit::Close),
            false,
        );
        self.fill([12, 48, 388, 49], p.line);

        let count = state.count();
        if count == 0 {
            let hint = match state.page {
                Page::Shelf if state.drop_active => "松开以收集文件",
                Page::Shelf => "把文件拖到这里",
                Page::Clipboard if !state.enabled => "剪贴板已关闭",
                Page::Clipboard => "复制的文字会出现在这里",
            };
            self.text(
                hint,
                [20, ROW_TOP, 380, 272],
                if state.drop_active { p.accent } else { p.muted },
                DT_CENTER,
            );
        }

        for row in state.offset..(state.offset + VISIBLE_ROWS).min(count) {
            let top = ROW_TOP + (row - state.offset) as i32 * ROW_HEIGHT;
            let bottom = top + ROW_HEIGHT;
            if state.focus_row == Some(row) || state.hover == Some(Hit::Row(row)) {
                self.fill([12, top, 388, bottom - 1], p.surface);
            }
            if state.focus_row == Some(row) {
                self.fill([12, top + 4, 14, bottom - 4], p.accent);
            }
            match state.page {
                Page::Shelf => {
                    let path = &state.files[row];
                    let name = path
                        .file_name()
                        .unwrap_or(path.as_os_str())
                        .to_string_lossy();
                    self.text(&name, [20, top + 2, 276, top + 24], p.ink, DT_LEFT);
                    if let Some(parent) = path.parent() {
                        self.text(
                            &parent.to_string_lossy(),
                            [20, top + 21, 276, bottom - 2],
                            p.muted,
                            DT_LEFT,
                        );
                    }
                    self.button(
                        "定位",
                        [284, top + 4, 336, bottom - 4],
                        state.hover == Some(Hit::Locate(row)),
                        false,
                    );
                    self.button(
                        "移除",
                        [336, top + 4, 388, bottom - 4],
                        state.hover == Some(Hit::Remove(row)),
                        false,
                    );
                }
                Page::Clipboard => {
                    if let Some(index) = state.history_index(row) {
                        let entry = &state.history.entries[index];
                        let preview: String = entry
                            .text
                            .chars()
                            .take(240)
                            .map(|character| {
                                if character.is_control() {
                                    ' '
                                } else {
                                    character
                                }
                            })
                            .collect();
                        self.text(&preview, [20, top, 308, bottom], p.ink, DT_LEFT);
                        self.button(
                            if entry.pinned {
                                "取消固定"
                            } else {
                                "固定"
                            },
                            [320, top + 4, 388, bottom - 4],
                            state.hover == Some(Hit::Pin(row)),
                            entry.pinned,
                        );
                    }
                }
            }
            self.fill([16, bottom - 1, 384, bottom], p.line);
        }

        if count > VISIBLE_ROWS {
            let track = ROW_HEIGHT * VISIBLE_ROWS as i32;
            let thumb = ((track as usize * VISIBLE_ROWS) / count).max(12) as i32;
            let top =
                ROW_TOP + (track - thumb) * state.offset as i32 / (count - VISIBLE_ROWS) as i32;
            self.fill([392, top, 394, top + thumb], p.muted);
        }

        let hint = if state.drop_active {
            "松开以收集文件"
        } else if !state.status.is_empty() {
            state.status
        } else {
            match state.page {
                Page::Shelf if count > 0 => "点击打开 · 按住文件名拖出",
                Page::Shelf => "移除记录会保留原文件",
                Page::Clipboard if !state.enabled => "设置 → 待办与置物 → 剪贴板",
                Page::Clipboard if count > 0 => "点击文字重新复制",
                Page::Clipboard => "历史保存在本机",
            }
        };
        self.text(
            hint,
            [16, 280, 384, 312],
            if state.drop_active { p.accent } else { p.muted },
            DT_LEFT,
        );
        if count > 0 {
            let label = if count > VISIBLE_ROWS {
                format!(
                    "{}–{} / {count}",
                    state.offset + 1,
                    (state.offset + VISIBLE_ROWS).min(count)
                )
            } else {
                count.to_string()
            };
            self.text(&label, [304, 280, 384, 312], p.muted, DT_RIGHT);
        }
    }
}

pub(super) fn draw(hwnd: HWND) {
    unsafe {
        let mut paint = PAINTSTRUCT::default();
        let destination = BeginPaint(hwnd, &mut paint);
        with_state(hwnd, |state| {
            let width = scale(hwnd, WIDTH);
            let height = scale(hwnd, HEIGHT);
            let buffer = CreateCompatibleDC(destination);
            let bitmap = CreateCompatibleBitmap(destination, width, height);
            let use_buffer = !buffer.is_invalid() && !bitmap.is_invalid();
            let dc = if use_buffer { buffer } else { destination };
            let old_bitmap = use_buffer.then(|| SelectObject(buffer, bitmap));
            let font = CreateFontW(
                -scale(hwnd, 14),
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                w!("Segoe UI"),
            );
            let previous = SelectObject(dc, font);
            SetBkMode(dc, TRANSPARENT);

            let painter = Painter {
                hwnd,
                dc,
                palette: Palette::new(state.light),
            };
            painter.fill([0, 0, WIDTH, HEIGHT], painter.palette.background);
            painter.content(state);

            SelectObject(dc, previous);
            if let Some(old_bitmap) = old_bitmap {
                let _ = BitBlt(destination, 0, 0, width, height, buffer, 0, 0, SRCCOPY);
                SelectObject(buffer, old_bitmap);
            }
            let _ = DeleteObject(font);
            let _ = DeleteObject(bitmap);
            let _ = DeleteDC(buffer);
        });
        let _ = EndPaint(hwnd, &paint);
    }
}
