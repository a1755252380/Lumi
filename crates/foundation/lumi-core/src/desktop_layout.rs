//! 桌面层与编辑面板共用同一套 DIP 布局。避让结果仅用于显示，绝不写回用户坐标。
use crate::config::DesktopWidgets;
use serde::{Deserialize, Serialize};
use windows::{
    Win32::{
        Foundation::{BOOL, HANDLE, HWND, LPARAM, RECT},
        UI::WindowsAndMessaging::*,
    },
    core::w,
};

pub const NAMES: [&str; 8] = [
    "艺术时钟",
    "音乐唱片",
    "硬件监控",
    "倒数日",
    "极简日历",
    "天气预报",
    "外设电量",
    "待办事项",
];
pub const MATERIALS: [&str; 5] = ["follow", "glass", "liquid", "clear", "solid"];
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Todo {
    pub text: String,
    pub done: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Card {
    pub locked: bool,
    pub scale: u32,
    pub material: String,
    pub opacity: u32,
    /// 自定义中心点，单位为万分之一屏。未设置时兼容旧百分比坐标。
    pub center: Option<[i32; 2]>,
    pub hide_done: bool,
}
impl Default for Card {
    fn default() -> Self {
        Self {
            locked: false,
            scale: 100,
            material: "follow".into(),
            opacity: 100,
            center: None,
            hide_done: false,
        }
    }
}
impl DesktopWidgets {
    pub fn switches(&self) -> [bool; 8] {
        [
            self.clock_enabled,
            self.lyric_card_enabled,
            self.system_ring_enabled,
            self.countdown_enabled,
            self.calendar_enabled,
            self.weather_enabled,
            self.battery_enabled,
            self.todo_enabled,
        ]
    }
    pub fn toggle(&mut self, i: usize, on: bool) {
        let field = match i {
            0 => &mut self.clock_enabled,
            1 => &mut self.lyric_card_enabled,
            2 => &mut self.system_ring_enabled,
            3 => &mut self.countdown_enabled,
            4 => &mut self.calendar_enabled,
            5 => &mut self.weather_enabled,
            6 => &mut self.battery_enabled,
            7 => &mut self.todo_enabled,
            _ => return,
        };
        *field = on;
    }
    pub fn scale(&self, i: usize) -> f32 {
        (if i == 0 {
            self.clock_scale
        } else {
            self.cards[i].scale
        })
        .clamp(60, 180) as f32
            / 100.
    }
    pub fn base_size(&self, i: usize) -> [f32; 2] {
        match i {
            0 => match self.clock_style.as_str() {
                "flip_card" => [248., 186.],
                "glass_pill" => [324., 124.],
                _ => [if self.clock_show_seconds { 424. } else { 324. }, 156.],
            },
            1 => [276., 92.],
            2 => [232., 92.],
            3 => [232., 84.],
            4 => [252., 223.],
            5 => [232., 134.],
            6 => [244., 126.],
            _ => [260., 166.],
        }
    }
    fn preferred(&self, i: usize) -> [f32; 2] {
        if let Some(xy) = self.cards[i].center {
            return xy.map(|n| n.clamp(0, 10000) as f32 / 10000.);
        }
        match i {
            0 => [self.clock_x_pct, self.clock_y_pct],
            1 => [self.lyric_card_x_pct, self.lyric_card_y_pct],
            2 => [self.system_ring_x_pct, self.system_ring_y_pct],
            3 => [self.countdown_x_pct, self.countdown_y_pct],
            4 => [88, 17],
            5 => [12, 14],
            6 => [12, 48],
            _ => [88, 78],
        }
        .map(|n| n.min(100) as f32 / 100.)
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Area {
    pub fn overlap(self, r: Self) -> f32 {
        ((self.x + self.w).min(r.x + r.w) - self.x.max(r.x) + 10.).max(0.)
            * ((self.y + self.h).min(r.y + r.h) - self.y.max(r.y) + 10.).max(0.)
    }
    pub fn center(self, screen: [f32; 2]) -> [i32; 2] {
        [
            (self.x + self.w * 0.5) / screen[0],
            (self.y + self.h * 0.5) / screen[1],
        ]
        .map(|n| (n.clamp(0., 1.) * 10000.).round() as i32)
    }
}
/// 每次从期望坐标重新计算，不累计偏移。锁定项和用户放过的位置先占位。
pub fn layout(cfg: &DesktopWidgets, screen: [f32; 2], blocks: &[Area]) -> [Area; 8] {
    let mut result = [Area::default(); 8];
    let mut used = if cfg.avoid { blocks.to_vec() } else { vec![] };
    let mut ids = [0, 1, 2, 3, 4, 5, 6, 7];
    ids.sort_by_key(|&i| (!cfg.cards[i].locked, cfg.cards[i].center.is_none()));
    for i in ids {
        if !cfg.switches()[i] {
            continue;
        }
        let [w, h] = cfg.base_size(i).map(|n| n * cfg.scale(i));
        let [px, py] = cfg.preferred(i);
        let limit = |n: f32, span: f32, len: f32| n.clamp(6., (span - len - 6.).max(6.));
        let x = limit(px * screen[0] - w / 2., screen[0], w);
        let y = limit(py * screen[1] - h / 2., screen[1], h);
        let mut best = Area { x, y, w, h };
        if cfg.avoid && used.iter().any(|&r| best.overlap(r) > 0.) {
            let mut xs = vec![x];
            let mut ys = vec![y];
            for r in &used {
                xs.extend([r.x - w - 12., r.x + r.w + 12.]);
                ys.extend([r.y - h - 12., r.y + r.h + 12.]);
            }
            let mut score = f32::INFINITY;
            for a in xs {
                for &b in &ys {
                    let r = Area {
                        x: limit(a, screen[0], w),
                        y: limit(b, screen[1], h),
                        w,
                        h,
                    };
                    let cost = (r.x - x).powi(2)
                        + (r.y - y).powi(2)
                        + used.iter().map(|&q| r.overlap(q)).sum::<f32>() * 10000.;
                    if cost < score {
                        score = cost;
                        best = r;
                    }
                }
            }
        }
        result[i] = best;
        used.push(best);
    }
    result
}

// 窗口属性随 HWND 销毁自动清除，跨进程只传屏幕坐标，不交换配置或进程内指针。
const KEYS: [windows::core::PCWSTR; 4] = [
    w!("Lumi.Widget.Left"),
    w!("Lumi.Widget.Top"),
    w!("Lumi.Widget.Right"),
    w!("Lumi.Widget.Bottom"),
];
pub fn publish(hwnd: HWND, rect: RECT) {
    for (key, n) in KEYS
        .into_iter()
        .zip([rect.left, rect.top, rect.right, rect.bottom])
    {
        // SAFETY: 值仅作为有符号整数使用，偏置避开空句柄。
        unsafe {
            let _ = SetPropW(hwnd, key, HANDLE((n as isize + 1_000_000) as *mut _));
        }
    }
}
pub fn editing() -> bool {
    // SAFETY: 只检查独立编辑窗口是否可见，异常退出不遗留编辑标志。
    unsafe {
        FindWindowW(None, w!("Lumi · 桌面组件编辑")).is_ok_and(|h| IsWindowVisible(h).as_bool())
    }
}
pub fn obstacles(work: RECT, dpi: u32) -> Vec<Area> {
    unsafe extern "system" fn read(h: HWND, p: LPARAM) -> BOOL {
        // SAFETY: EnumWindows 同步调用；p 仅在本次枚举期间指向局部向量。
        unsafe {
            let out = &mut *(p.0 as *mut Vec<RECT>);
            if !IsWindowVisible(h).as_bool() {
                return BOOL(1);
            }
            let mut cls = [0u16; 64];
            let n = GetClassNameW(h, &mut cls);
            let class = String::from_utf16_lossy(&cls[..n as usize]);
            if matches!(class.as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
                let mut r = RECT::default();
                if GetWindowRect(h, &mut r).is_ok() {
                    out.push(r)
                }
            } else if matches!(class.as_str(), "Lumi.Overlay" | "Lumi.Visualizer") {
                let [left, top, right, bottom] =
                    KEYS.map(|k| (GetPropW(h, k).0 as isize).saturating_sub(1_000_000) as i32);
                if left < right
                    && top < bottom
                    && [left, top, right, bottom]
                        .iter()
                        .all(|n| n.unsigned_abs() < 500000)
                {
                    out.push(RECT {
                        left,
                        top,
                        right,
                        bottom,
                    })
                }
            }
            BOOL(1)
        }
    }
    let mut rects: Vec<RECT> = Vec::new();
    // SAFETY: 回调不保存传入的引用。
    unsafe {
        let _ = EnumWindows(Some(read), LPARAM((&mut rects as *mut Vec<RECT>) as isize));
    }
    let f = 96. / dpi.max(1) as f32;
    rects
        .into_iter()
        .filter(|r| {
            r.left < work.right && r.right > work.left && r.top < work.bottom && r.bottom > work.top
        })
        .take(24)
        .map(|r| Area {
            x: (r.left - work.left) as f32 * f,
            y: (r.top - work.top) as f32 * f,
            w: (r.right - r.left) as f32 * f,
            h: (r.bottom - r.top) as f32 * f,
        })
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn avoids_and_restores() {
        let mut c = DesktopWidgets::default();
        for i in 0..8 {
            c.toggle(i, true)
        }
        let b = [
            Area {
                x: 490.,
                y: 0.,
                w: 300.,
                h: 130.,
            },
            Area {
                x: 1190.,
                y: 200.,
                w: 90.,
                h: 460.,
            },
            Area {
                x: 0.,
                y: 690.,
                w: 1280.,
                h: 30.,
            },
        ];
        let screen = [1280., 720.];
        let initial = layout(&c, screen, &[]);
        let placed = layout(&c, screen, &b);
        for (i, r) in placed.iter().enumerate() {
            for &a in b.iter().chain(&placed[..i]) {
                assert_eq!(r.overlap(a), 0., "{i} {r:?} {a:?}");
            }
        }
        assert_eq!(initial, layout(&c, screen, &[]));
    }
    #[test]
    fn old_config_roundtrip() {
        let mut c: DesktopWidgets = toml::from_str("enabled=true\nclock_x_pct=13").unwrap();
        assert_eq!(c.clock_x_pct, 13);
        c.cards[1].center = Some([112, 4200]);
        c.todos.push(Todo {
            text: "验收".into(),
            done: true,
        });
        assert_eq!(
            toml::from_str::<DesktopWidgets>(&toml::to_string(&c).unwrap()).unwrap(),
            c
        );
    }
}
