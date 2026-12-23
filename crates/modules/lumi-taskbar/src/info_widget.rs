//! Lightweight on-demand taskbar info widget (network speed / CPU & RAM).
//! Renders only into verified free blank space on the taskbar and hides
//! automatically whenever space is insufficient so native icons are never covered.

use std::time::{Duration, Instant};

use lumi_core::config::Taskbar;
use windows::{
    Win32::{
        Foundation::{COLORREF, FILETIME, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
        Graphics::Gdi::*,
        NetworkManagement::IpHelper::{
            FreeMibTable, GetIfTable2, IF_TYPE_SOFTWARE_LOOPBACK, MIB_IF_ROW2, MIB_IF_TABLE2,
        },
        System::{
            LibraryLoader::GetModuleHandleW,
            SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
            Threading::GetSystemTimes,
        },
        UI::WindowsAndMessaging::*,
    },
    core::{PCWSTR, w},
};

const WIDGET_CLASS: PCWSTR = w!("LumiTaskbarInfoWidget");

fn ensure_widget_class() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        unsafe extern "system" fn wnd_proc(
            hwnd: HWND,
            msg: u32,
            wp: WPARAM,
            lp: LPARAM,
        ) -> LRESULT {
            if msg == WM_NCHITTEST {
                return LRESULT(HTTRANSPARENT as isize);
            }
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        unsafe {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: WIDGET_CLASS,
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
        }
    });
}

#[derive(Default)]
pub(super) struct MetricsSampler {
    last_time: Option<Instant>,
    last_cpu: Option<(u64, u64)>,
    last_net: Option<(u64, u64)>,
    pub text: String,
}

impl MetricsSampler {
    pub fn poll(&mut self, now: Instant, mode: &str, interval_ms: u32) -> bool {
        if self
            .last_time
            .is_some_and(|t| now.duration_since(t) < Duration::from_millis(interval_ms as u64))
        {
            return false;
        }
        let dt = self
            .last_time
            .map(|t| now.saturating_duration_since(t).as_secs_f64())
            .unwrap_or(0.);
        let need_net = matches!(mode, "net" | "all");
        let need_sys = matches!(mode, "system" | "all");

        let net_speed = if need_net {
            let cur = sample_network_rx_tx();
            let speed = cur.zip(self.last_net).and_then(|((rx, tx), (prx, ptx))| {
                (dt > 0.05).then(|| {
                    (
                        rx.saturating_sub(prx) as f64 / dt,
                        tx.saturating_sub(ptx) as f64 / dt,
                    )
                })
            });
            self.last_net = cur;
            speed
        } else {
            self.last_net = None;
            None
        };

        let (cpu_pct, ram_pct) = if need_sys {
            let cur_cpu = sample_cpu_times();
            let pct = cur_cpu
                .zip(self.last_cpu)
                .and_then(|((idle, total), (pi, pt))| {
                    let d_total = total.checked_sub(pt)?;
                    (d_total > 0).then(|| {
                        (1. - idle.saturating_sub(pi) as f64 / d_total as f64).clamp(0., 1.) * 100.
                    })
                });
            self.last_cpu = cur_cpu;
            (pct, sample_ram_percent())
        } else {
            self.last_cpu = None;
            (None, None)
        };

        self.last_time = Some(now);
        let next = format_metrics(mode, net_speed, cpu_pct, ram_pct);
        let changed = next != self.text;
        self.text = next;
        changed
    }
}

pub(super) fn format_rate(bytes_per_sec: f64, compact: bool) -> String {
    if bytes_per_sec >= 1024. * 1024. {
        let mb = bytes_per_sec / (1024. * 1024.);
        if compact {
            format!("{mb:.1}M")
        } else {
            format!("{mb:.1} MB/s")
        }
    } else {
        let kb = bytes_per_sec / 1024.;
        if compact {
            format!("{kb:.0}K")
        } else {
            format!("{kb:.0} KB/s")
        }
    }
}

pub(super) fn format_metrics(
    mode: &str,
    net: Option<(f64, f64)>,
    cpu: Option<f64>,
    ram: Option<u32>,
) -> String {
    let net_str = |compact| match net {
        Some((rx, tx)) => format!(
            "↓{} ↑{}",
            format_rate(rx, compact),
            format_rate(tx, compact)
        ),
        None => "↓-- ↑--".into(),
    };
    let sys_str = || {
        let c = cpu.map_or("--%".into(), |v| format!("{v:.0}%"));
        let r = ram.map_or("--%".into(), |v| format!("{v}%"));
        format!("CPU {c}  RAM {r}")
    };
    match mode {
        "system" => sys_str(),
        "all" => format!("{} · {}", net_str(true), sys_str()),
        _ => net_str(false),
    }
}

fn sample_cpu_times() -> Option<(u64, u64)> {
    let (mut idle, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: 只读系统 CPU 时间计数。
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    Some((ticks(idle), ticks(kernel).saturating_add(ticks(user))))
}

fn sample_ram_percent() -> Option<u32> {
    let mut mem = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: 只读全局内存占用率。
    unsafe { GlobalMemoryStatusEx(&mut mem) }
        .ok()
        .map(|_| mem.dwMemoryLoad)
}

fn sample_network_rx_tx() -> Option<(u64, u64)> {
    let mut table: *mut MIB_IF_TABLE2 = core::ptr::null_mut();
    // SAFETY: GetIfTable2 分配的表在读取后立即通过 FreeMibTable 释放。
    unsafe {
        if GetIfTable2(&mut table).0 != 0 || table.is_null() {
            return None;
        }
        let count = (*table).NumEntries as usize;
        let rows = core::slice::from_raw_parts(
            core::ptr::addr_of!((*table).Table).cast::<MIB_IF_ROW2>(),
            count,
        );
        let (rx, tx) = rows
            .iter()
            .filter(|row| row.Type != IF_TYPE_SOFTWARE_LOOPBACK && row.OperStatus.0 == 1)
            .fold((0u64, 0u64), |(r, t), row| {
                (
                    r.saturating_add(row.InOctets),
                    t.saturating_add(row.OutOctets),
                )
            });
        FreeMibTable(table.cast());
        Some((rx, tx))
    }
}

/// 在任务栏的已占用控件区间外寻找足够宽的连续空白槽位；空间不足时返回 None，绝不遮挡原生图标。
pub(super) fn find_free_slot(
    bar_rect: RECT,
    occupied: &[RECT],
    tray: Option<RECT>,
    required_w: i32,
    pad: i32,
    prefer_right: bool,
) -> Option<RECT> {
    let mut blocked: Vec<(i32, i32)> = occupied
        .iter()
        .chain(tray.iter())
        .filter(|r| r.right > bar_rect.left && r.left < bar_rect.right)
        .map(|r| (r.left.max(bar_rect.left), r.right.min(bar_rect.right)))
        .collect();
    blocked.sort_unstable();
    let mut merged: Vec<(i32, i32)> = Vec::new();
    for (l, r) in blocked {
        if let Some(tail) = merged.last_mut()
            && l <= tail.1
        {
            tail.1 = tail.1.max(r);
        } else {
            merged.push((l, r));
        }
    }
    let mut gaps = Vec::new();
    let mut cursor = bar_rect.left;
    for (l, r) in merged {
        if l - cursor >= required_w + pad * 2 {
            gaps.push((cursor + pad, l - pad));
        }
        cursor = cursor.max(r);
    }
    if bar_rect.right - cursor >= required_w + pad * 2 {
        gaps.push((cursor + pad, bar_rect.right - pad));
    }
    let &(gl, gr) = if prefer_right {
        gaps.last()?
    } else {
        gaps.first()?
    };
    let left = if prefer_right { gr - required_w } else { gl };
    Some(RECT {
        left,
        top: bar_rect.top,
        right: left + required_w,
        bottom: bar_rect.bottom,
    })
}

pub(super) struct InfoWidgetOverlay {
    hwnd: HWND,
    last_rect: Option<RECT>,
    last_text: String,
    last_light: bool,
}

impl InfoWidgetOverlay {
    pub fn new() -> Option<Self> {
        ensure_widget_class();
        // SAFETY: 鼠标穿透、不抢焦点的轻量顶层信息浮窗。
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | WS_EX_TOPMOST,
                WIDGET_CLASS,
                w!(""),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )
            .ok()?
        };
        Some(Self {
            hwnd,
            last_rect: None,
            last_text: String::new(),
            last_light: false,
        })
    }

    pub fn hide(&mut self) {
        if self.last_rect.take().is_some() {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }

    pub fn sync(
        &mut self,
        bar_rect: RECT,
        occupied: &[RECT],
        tray: Option<RECT>,
        c: &Taskbar,
        text: &str,
        view: (f32, bool),
    ) {
        let (scale, light) = view;
        if text.is_empty() {
            self.hide();
            return;
        }
        let est_w = ((text.chars().count() as f32 * 7.2 + 20.) * scale).round() as i32;
        let required_w = est_w.clamp((96. * scale) as i32, (280. * scale) as i32);
        let pad = (8. * scale).round() as i32;
        let Some(slot) = find_free_slot(
            bar_rect,
            occupied,
            tray,
            required_w,
            pad,
            c.info_widget_side != "left",
        ) else {
            self.hide();
            return;
        };
        if self.last_rect == Some(slot) && self.last_text == text && self.last_light == light {
            return;
        }
        if self.render(slot, text, scale, light) {
            self.last_rect = Some(slot);
            self.last_text.clear();
            self.last_text.push_str(text);
            self.last_light = light;
        }
    }

    fn render(&self, slot: RECT, text: &str, scale: f32, light: bool) -> bool {
        let w = (slot.right - slot.left).max(1);
        let h = (slot.bottom - slot.top).max(1);
        // SAFETY: 使用 32 位 DIB 绘制文本并修正文本像素 Alpha 后提交给 UpdateLayeredWindow。
        unsafe {
            let screen_dc = GetDC(None);
            if screen_dc.is_invalid() {
                return false;
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            if mem_dc.is_invalid() {
                let _ = ReleaseDC(None, screen_dc);
                return false;
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut core::ffi::c_void = core::ptr::null_mut();
            let Ok(bmp) = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(mem_dc);
                let _ = ReleaseDC(None, screen_dc);
                return false;
            };
            let len = (w as usize) * (h as usize);
            let pixels = core::slice::from_raw_parts_mut(bits.cast::<u32>(), len);
            pixels.fill(0);
            let old_bmp = SelectObject(mem_dc, bmp);
            let font_h = -((12. * scale).round() as i32);
            let font = CreateFontW(
                font_h,
                0,
                0,
                0,
                FW_MEDIUM.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET.0 as u32,
                OUT_DEFAULT_PRECIS.0 as u32,
                CLIP_DEFAULT_PRECIS.0 as u32,
                ANTIALIASED_QUALITY.0 as u32,
                (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
                w!("Segoe UI"),
            );
            let old_font = SelectObject(mem_dc, font);
            SetBkMode(mem_dc, TRANSPARENT);
            // 先用纯白绘制文本到黑底以提取抗锯齿覆盖度，再按明暗主题着色并合成柔和胶囊底色。
            SetTextColor(mem_dc, COLORREF(0x00FF_FFFF));
            let mut wide: Vec<u16> = text.encode_utf16().collect();
            let mut rc = RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            };
            DrawTextW(
                mem_dc,
                &mut wide,
                &mut rc,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            let (tr, tg, tb) = if light {
                (24u32, 24u32, 28u32)
            } else {
                (245u32, 247u32, 250u32)
            };
            for px in pixels.iter_mut() {
                let cov = (*px & 0xff).max((*px >> 8) & 0xff).max((*px >> 16) & 0xff);
                if cov > 0 {
                    let a = cov;
                    let pr = (tr * a + 127) / 255;
                    let pg = (tg * a + 127) / 255;
                    let pb = (tb * a + 127) / 255;
                    *px = (a << 24) | (pr << 16) | (pg << 8) | pb;
                } else {
                    *px = 0;
                }
            }
            let dst = POINT {
                x: slot.left,
                y: slot.top,
            };
            let sz = SIZE { cx: w, cy: h };
            let src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let ok = UpdateLayeredWindow(
                self.hwnd,
                screen_dc,
                Some(&dst),
                Some(&sz),
                mem_dc,
                Some(&src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
            .is_ok();
            let _ = SelectObject(mem_dc, old_font);
            let _ = DeleteObject(font);
            let _ = SelectObject(mem_dc, old_bmp);
            let _ = DeleteObject(bmp);
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);
            if ok {
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    slot.left,
                    slot.top,
                    w,
                    h,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
            ok
        }
    }
}

impl Drop for InfoWidgetOverlay {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_slot_avoids_icons_and_hides_when_crowded() {
        let bar = RECT {
            left: 0,
            top: 0,
            right: 1000,
            bottom: 48,
        };
        let icons = [
            RECT {
                left: 10,
                top: 0,
                right: 80,
                bottom: 48,
            },
            RECT {
                left: 320,
                top: 0,
                right: 680,
                bottom: 48,
            },
        ];
        let tray = Some(RECT {
            left: 860,
            top: 0,
            right: 1000,
            bottom: 48,
        });
        // 右侧空白区 [680..860] 宽 180，放 140px 组件应贴近托盘左侧且不重叠
        let right = find_free_slot(bar, &icons, tray, 140, 8, true).unwrap();
        assert!(right.left >= 688 && right.right <= 852);
        // 左侧空白区 [80..320] 宽 240，放 140px 组件应靠左放置
        let left = find_free_slot(bar, &icons, tray, 140, 8, false).unwrap();
        assert!(left.left >= 88 && left.right <= 312);
        // 若空间不足（需要 300px），必须返回 None，绝不遮挡原生图标
        assert!(find_free_slot(bar, &icons, tray, 300, 8, true).is_none());
    }

    #[test]
    fn formats_network_and_system_metrics_cleanly() {
        assert_eq!(
            format_metrics("net", Some((2.5 * 1024. * 1024., 128. * 1024.)), None, None),
            "↓2.5 MB/s ↑128 KB/s"
        );
        assert_eq!(
            format_metrics("system", None, Some(23.4), Some(61)),
            "CPU 23%  RAM 61%"
        );
        assert_eq!(
            format_metrics(
                "all",
                Some((1024. * 1024., 512. * 1024.)),
                Some(12.0),
                Some(45)
            ),
            "↓1.0M ↑512K · CPU 12%  RAM 45%"
        );
    }
}
