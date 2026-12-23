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

mod instances;
pub use instances::*;
pub const COUNT: usize = 9;
pub const COMPANION_WIDGET_INDEX: usize = 8;
pub const NAMES: [&str; COUNT] = [
    "艺术时钟",
    "音乐唱片",
    "硬件监控",
    "倒数日",
    "极简日历",
    "天气预报",
    "外设电量",
    "待办事项",
    "陪伴聊天",
];

/// 兼容旧配置中 8 项 cards 数组，自动用默认卡片补齐新增槽位。
pub fn deserialize_cards<'de, D>(deserializer: D) -> Result<[Card; COUNT], D::Error>
where
    D: serde::Deserializer<'de>,
{
    let items = Vec::<Card>::deserialize(deserializer)?;
    let mut cards: [Card; COUNT] = Default::default();
    for (slot, item) in cards.iter_mut().zip(items) {
        *slot = item;
    }
    Ok(cards)
}
pub const MATERIALS: [&str; 9] = [
    "follow",
    "glass",
    "liquid",
    "clear",
    "solid",
    "mica",
    "metal",
    "paper",
    "borderless",
];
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
    /// 独立显示器设备名（如 `\\.\DISPLAY1`）。为 `None` 时跟随全局 `DesktopWidgets.monitor`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monitor: Option<String>,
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
            monitor: None,
        }
    }
}
impl DesktopWidgets {
    pub fn switches(&self) -> [bool; COUNT] {
        [
            self.clock_enabled,
            self.lyric_card_enabled,
            self.system_ring_enabled,
            self.countdown_enabled,
            self.calendar_enabled,
            self.weather_enabled,
            self.battery_enabled,
            self.todo_enabled,
            self.companion_enabled,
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
            8 => &mut self.companion_enabled,
            _ => return,
        };
        *field = on;
    }
    pub fn scale(&self, i: usize) -> f32 {
        (if i == 0 {
            self.clock_scale
        } else {
            self.card(i).scale
        })
        .clamp(60, 180) as f32
            / 100.
    }
    pub fn base_size(&self, i: usize) -> [f32; 2] {
        let (style, seconds) = if (COUNT..self.slot_count()).contains(&i) {
            let copy = &self.instances[i - COUNT];
            (copy.clock_style.as_str(), copy.seconds)
        } else {
            (self.clock_style.as_str(), self.clock_show_seconds)
        };
        match self.kind(i) {
            0 => match style {
                "flip_card" => [248., 186.],
                "glass_pill" => [324., 124.],
                "minimal_typo" => [if seconds { 424. } else { 324. }, 156.],
                _ => [396., 216.],
            },
            1 => [286., 96.],
            2 => [492., 216.],
            3 => [316., 214.],
            4 => [264., 228.],
            5 => [316., 214.],
            6 => [316., 214.],
            7 => [276., 178.],
            _ => [280., 144.],
        }
    }
    pub fn card_monitor_index(
        &self,
        i: usize,
        monitors: &[crate::display::Monitor],
    ) -> Option<usize> {
        if monitors.is_empty() {
            return None;
        }
        if let Some(name) = (i < self.slot_count())
            .then(|| self.card(i))
            .and_then(|c| c.monitor.as_deref())
        {
            if let Some(idx) = monitors.iter().position(|m| m.matches_name(name)) {
                return Some(idx);
            }
            // 目标显示器已断开时临时回退主屏，绝不改写已保存的 monitor 字段。
            return monitors.iter().position(|m| m.primary).or(Some(0));
        }
        let secondary = self.monitor.eq_ignore_ascii_case("secondary");
        monitors
            .iter()
            .position(|m| m.primary != secondary)
            .or_else(|| monitors.iter().position(|m| m.primary))
            .or(Some(0))
    }
    fn preferred(&self, i: usize) -> [f32; 2] {
        if let Some(xy) = self.card(i).center {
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
            7 => [88, 78],
            _ => [12, 82],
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
/// 轻度边缘吸附：靠近屏幕四边舒适边距、屏幕中线或同屏其他组件边缘时吸附，超出阈值立即脱离。
pub const SNAP_THRESHOLD: f32 = 10.0;
pub const SNAP_EDGE_MARGIN: f32 = 12.0;

pub fn snap_area(candidate: Area, screen: [f32; 2], peers: &[Area], threshold: f32) -> Area {
    let min_x = 6.0;
    let max_x = (screen[0] - candidate.w - 6.0).max(min_x);
    let min_y = 6.0;
    let max_y = (screen[1] - candidate.h - 6.0).max(min_y);

    let mut x = candidate.x.clamp(min_x, max_x);
    let mut y = candidate.y.clamp(min_y, max_y);
    if threshold <= 0.0 {
        return Area { x, y, ..candidate };
    }

    let mut best_dx = threshold + 1.0;
    let mut snapped_x = x;
    let mut try_x = |target_x: f32| {
        let clamped = target_x.clamp(min_x, max_x);
        let d = (clamped - x).abs();
        if d <= threshold && d < best_dx {
            best_dx = d;
            snapped_x = clamped;
        }
    };
    try_x(SNAP_EDGE_MARGIN);
    try_x(screen[0] - SNAP_EDGE_MARGIN - candidate.w);
    try_x((screen[0] - candidate.w) * 0.5);
    for peer in peers {
        if peer.w <= 0.0 || peer.h <= 0.0 {
            continue;
        }
        try_x(peer.x);
        try_x(peer.x + peer.w - candidate.w);
        try_x(peer.x - candidate.w - SNAP_EDGE_MARGIN);
        try_x(peer.x + peer.w + SNAP_EDGE_MARGIN);
    }
    x = snapped_x;

    let mut best_dy = threshold + 1.0;
    let mut snapped_y = y;
    let mut try_y = |target_y: f32| {
        let clamped = target_y.clamp(min_y, max_y);
        let d = (clamped - y).abs();
        if d <= threshold && d < best_dy {
            best_dy = d;
            snapped_y = clamped;
        }
    };
    try_y(SNAP_EDGE_MARGIN);
    try_y(screen[1] - SNAP_EDGE_MARGIN - candidate.h);
    try_y((screen[1] - candidate.h) * 0.5);
    for peer in peers {
        if peer.w <= 0.0 || peer.h <= 0.0 {
            continue;
        }
        try_y(peer.y);
        try_y(peer.y + peer.h - candidate.h);
        try_y(peer.y - candidate.h - SNAP_EDGE_MARGIN);
        try_y(peer.y + peer.h + SNAP_EDGE_MARGIN);
    }
    y = snapped_y;

    Area { x, y, ..candidate }
}

/// 每次从期望坐标重新计算，不累计偏移。锁定项和用户放过的位置先占位。
pub fn layout(cfg: &DesktopWidgets, screen: [f32; 2], blocks: &[Area]) -> [Area; COUNT] {
    layout_subset(cfg, screen, blocks, cfg.switches())
}

/// 仅对 `mask[i] == true` 的卡片在当前显示器工作区内排版，用于多屏独立布局。
pub fn layout_subset(
    cfg: &DesktopWidgets,
    screen: [f32; 2],
    blocks: &[Area],
    mask: [bool; COUNT],
) -> [Area; COUNT] {
    layout_slots(cfg, screen, blocks, mask)
}
pub fn layout_slots<const N: usize>(
    cfg: &DesktopWidgets,
    screen: [f32; 2],
    blocks: &[Area],
    mut mask: [bool; N],
) -> [Area; N] {
    for flag in mask.iter_mut().skip(cfg.slot_count()) {
        *flag = false;
    }
    // 卡片变大后小屏可能排不开。仅在实际发生遮挡时等比收紧，换屏后恢复原尺寸。
    let mut result = place_cards(cfg, screen, blocks, 1., mask);
    // 显式放大的布局或用户已手动自由定位的布局优先保留用户设置的比例。
    if cfg.avoid
        && mask
            .iter()
            .enumerate()
            .all(|(i, &on)| !on || (cfg.scale(i) <= 1. && cfg.card(i).center.is_none()))
    {
        for fit in [0.94, 0.88, 0.82, 0.76, 0.70, 0.64] {
            if !result.iter().enumerate().any(|(i, a)| {
                a.w > 0.
                    && blocks
                        .iter()
                        .chain(&result[..i])
                        .any(|&b| b.w > 0. && a.overlap(b) > 0.)
            }) {
                break;
            }
            result = place_cards(cfg, screen, blocks, fit, mask);
        }
    }
    result
}
fn place_cards<const N: usize>(
    cfg: &DesktopWidgets,
    screen: [f32; 2],
    blocks: &[Area],
    fit: f32,
    mask: [bool; N],
) -> [Area; N] {
    let mut result = [Area::default(); N];
    let mut used = if cfg.avoid { blocks.to_vec() } else { vec![] };
    let mut ids: [usize; N] = std::array::from_fn(|i| i);
    ids.sort_by_key(|&i| {
        if !mask[i] {
            (true, true)
        } else {
            (!cfg.card(i).locked, cfg.card(i).center.is_none())
        }
    });
    for i in ids {
        if !mask[i] {
            continue;
        }
        // 高 DPI 或切换到小屏时仅临时等比缩小，保留两侧边距和用户的期望尺寸。
        let [width, height] = cfg.base_size(i);
        let scale = (cfg.scale(i) * fit)
            .min((screen[0] - 12.).max(0.) / width)
            .min((screen[1] - 12.).max(0.) / height);
        let (w, h) = (width * scale, height * scale);
        let [px, py] = cfg.preferred(i);
        let limit = |n: f32, span: f32, len: f32| n.clamp(6., (span - len - 6.).max(6.));
        let x = limit(px * screen[0] - w / 2., screen[0], w);
        let y = limit(py * screen[1] - h / 2., screen[1], h);
        let mut best = Area { x, y, w, h };
        // 手动布局允许卡片重叠，仍要避开系统区域。仅调整绘制位置，不回写中心点。
        let obstacles = if cfg.card(i).center.is_some() {
            blocks
        } else {
            &used
        };
        if cfg.avoid && obstacles.iter().any(|&r| best.overlap(r) > 0.) {
            let mut xs = vec![x];
            let mut ys = vec![y];
            for r in obstacles {
                xs.extend([r.x - w - 12., r.x + r.w + 12.]);
                ys.extend([r.y - h - 12., r.y + r.h + 12.]);
            }
            let mut score = (f32::INFINITY, f32::INFINITY);
            for a in xs {
                for &b in &ys {
                    let r = Area {
                        x: limit(a, screen[0], w),
                        y: limit(b, screen[1], h),
                        w,
                        h,
                    };
                    let cost = (
                        obstacles.iter().map(|&q| r.overlap(q)).sum::<f32>(),
                        (r.x - x).powi(2) + (r.y - y).powi(2),
                    );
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
    fn small_work_areas_fit_cards_without_changing_saved_geometry() {
        let mut cfg = DesktopWidgets {
            enabled: true,
            clock_show_seconds: true,
            ..Default::default()
        };
        for i in 0..COUNT {
            cfg.toggle(i, true);
            cfg.cards[i].center = Some([9500, 9500]);
        }
        for scale in [60, 100, 180] {
            cfg.clock_scale = scale;
            for card in &mut cfg.cards {
                card.scale = scale;
            }
            let large = layout(&cfg, [1920., 1080.], &[]);
            for dpi in [96., 120., 144., 192.] {
                let screen = [1366., 720.].map(|n| n * 96. / dpi);
                for (i, r) in layout(&cfg, screen, &[]).iter().enumerate() {
                    assert!(
                        r.x >= 6.
                            && r.y >= 6.
                            && r.x + r.w <= screen[0] - 5.99
                            && r.y + r.h <= screen[1] - 5.99,
                        "{i} {dpi} {r:?}"
                    );
                    let [w, h] = cfg.base_size(i);
                    assert!((r.w / w - r.h / h).abs() < 0.001);
                    assert_eq!(cfg.card(i).center, Some([9500, 9500]));
                    assert!((large[i].w - w * scale as f32 / 100.).abs() < 0.001);
                }
            }
            assert_eq!(large, layout(&cfg, [1920., 1080.], &[]));
        }
    }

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
    fn manual_cards_avoid_only_system_surfaces_and_restore() {
        let mut cfg = DesktopWidgets {
            avoid: true,
            ..Default::default()
        };
        let screen = [1920., 1080.];
        for i in 0..COUNT {
            cfg.toggle(i, true);
            cfg.cards[i].center = Some([5000, 5000]);
        }
        let initial = layout(&cfg, screen, &[]);
        let dock = Area {
            x: 800.,
            y: 500.,
            w: 320.,
            h: 80.,
        };
        for a in initial {
            assert!(a.overlap(dock) > 0.);
        }
        for a in layout(&cfg, screen, &[dock]) {
            assert_eq!(a.overlap(dock), 0.);
        }
        assert_eq!(initial, layout(&cfg, screen, &[]));
        cfg.avoid = false;
        assert_eq!(initial, layout(&cfg, screen, &[dock]));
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

        // 旧配置文件中 cards 数组只有 8 项时，必须可平滑反序列化并默认关闭陪伴聊天卡片。
        let legacy_json = serde_json::json!({
            "enabled": true,
            "cards": vec![serde_json::json!({"scale": 115}); 8],
        });
        let upgraded: DesktopWidgets = serde_json::from_value(legacy_json).unwrap();
        assert_eq!(upgraded.cards.len(), COUNT);
        assert_eq!(upgraded.cards[0].scale, 115);
        assert_eq!(upgraded.cards[COMPANION_WIDGET_INDEX], Card::default());
        assert!(!upgraded.companion_enabled);
    }

    #[test]
    fn snap_area_snaps_gently_to_edges_center_and_peers() {
        let screen = [1920., 1080.];
        // 靠近左边距 12px（在 10px 阈值内）
        let near_left = snap_area(
            Area {
                x: 18.,
                y: 200.,
                w: 300.,
                h: 160.,
            },
            screen,
            &[],
            SNAP_THRESHOLD,
        );
        assert_eq!(near_left.x, SNAP_EDGE_MARGIN);
        assert_eq!(near_left.y, 200.);

        // 超出阈值不吸附
        let free = snap_area(
            Area {
                x: 40.,
                y: 200.,
                w: 300.,
                h: 160.,
            },
            screen,
            &[],
            SNAP_THRESHOLD,
        );
        assert_eq!(free.x, 40.);

        // 靠近同屏另一卡片右侧 + 12px 间距
        let peer = Area {
            x: 100.,
            y: 120.,
            w: 200.,
            h: 160.,
        };
        let near_peer = snap_area(
            Area {
                x: 318.,
                y: 125.,
                w: 200.,
                h: 160.,
            },
            screen,
            &[peer],
            SNAP_THRESHOLD,
        );
        assert_eq!(near_peer.x, 312.);
        assert_eq!(near_peer.y, 120.);
    }
}
