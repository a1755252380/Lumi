use lumi_core::{
    config::{DockBarConfig, DockEdge, DockHideMode},
    display::{Monitor, primary_monitor},
};

use crate::{DockCanvasItem, DockCanvasScreen};

/// 模拟画布视口参考宽高比（与 `DockLayoutCanvas` 内部绘制区比例一致），
/// 用于在保持各显示器真实长宽比的前提下居中铺满画布。
const STAGE_ASPECT: f32 = 4.0;
const STAGE_PAD_X: f32 = 0.045;
const STAGE_PAD_Y: f32 = 0.08;
const MONITOR_GAP_INSET: f32 = 0.008;

/// 抽象显示器几何，便于在单元测试中脱离 Win32 `HMONITOR` 构造多屏拓扑。
#[derive(Clone, Debug)]
struct ScreenRect {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    dpi: u32,
    primary: bool,
    label: String,
    resolution: String,
}

impl ScreenRect {
    fn width(&self) -> f32 {
        (self.right - self.left).max(1.0)
    }

    fn height(&self) -> f32 {
        (self.bottom - self.top).max(1.0)
    }
}

/// 单个 Dock 在画布上映射前的摘要。
#[derive(Clone, Debug)]
struct DockSummary {
    index: usize,
    name: String,
    short_name: String,
    edge_label: &'static str,
    hide_label: &'static str,
    edge: DockEdge,
    edge_align: f32,
    position: Option<[f32; 2]>,
    item_count: usize,
    selected: bool,
    auto_hide: bool,
    locked: bool,
    /// `None` 表示绑定的显示器已离线且未开启断屏回退主屏。
    monitor_index: Option<usize>,
    /// 绑定的显示器离线但临时回退到主屏。
    fallback_on_primary: bool,
}

pub struct DockCanvasLayout {
    pub screens: Vec<DockCanvasScreen>,
    pub items: Vec<DockCanvasItem>,
}

/// 根据当前多屏拓扑与全部 Dock 配置，计算模拟画布所需的归一化显示器框与 Dock 胶囊位置。
pub fn build_layout(
    bars: &[DockBarConfig],
    selected_index: usize,
    monitors: &[Monitor],
) -> DockCanvasLayout {
    let raw_screens = screens_from_monitors(monitors);
    let summaries: Vec<DockSummary> = bars
        .iter()
        .enumerate()
        .map(|(index, bar)| {
            let (monitor_index, fallback_on_primary) = resolve_monitor_index(monitors, bar);
            let item_count = bar
                .containers
                .iter()
                .map(|container| container.items.len())
                .sum();
            let is_desktop_sync = bar
                .desktop_sync
                .as_ref()
                .is_some_and(|sync| sync.enabled);
            DockSummary {
                index,
                name: if is_desktop_sync {
                    format!("Dock {} · 桌面联动", index + 1)
                } else {
                    format!("Dock {}", index + 1)
                },
                short_name: if is_desktop_sync {
                    format!("D{}·桌", index + 1)
                } else {
                    format!("D{}", index + 1)
                },
                edge_label: edge_label(bar.edge),
                hide_label: hide_mode_label(bar.hide_mode),
                edge: bar.edge,
                edge_align: bar.edge_align.clamp(0.0, 1.0),
                position: bar.position,
                item_count,
                selected: index == selected_index,
                auto_hide: !matches!(bar.hide_mode, DockHideMode::AlwaysVisible),
                locked: bar.locked,
                monitor_index: if monitors.is_empty() {
                    Some(0)
                } else {
                    monitor_index
                },
                fallback_on_primary,
            }
        })
        .collect();

    compute_layout(&raw_screens, &summaries)
}

fn screens_from_monitors(monitors: &[Monitor]) -> Vec<ScreenRect> {
    if monitors.is_empty() {
        return vec![ScreenRect {
            left: 0.0,
            top: 0.0,
            right: 1920.0,
            bottom: 1080.0,
            dpi: 96,
            primary: true,
            label: "主屏".into(),
            resolution: "1920×1080".into(),
        }];
    }

    monitors
        .iter()
        .enumerate()
        .map(|(index, monitor)| {
            let width = (monitor.area.right - monitor.area.left).max(1);
            let height = (monitor.area.bottom - monitor.area.top).max(1);
            let display_name = monitor
                .physical_displays
                .first()
                .map(|display| display.name.trim())
                .filter(|name| !name.is_empty());
            let label = match (monitor.primary, display_name) {
                (true, Some(name)) => format!("主屏 · {name}"),
                (true, None) => "主屏".into(),
                (false, Some(name)) => name.into(),
                (false, None) => format!("显示器 {}", index + 1),
            };
            ScreenRect {
                left: monitor.area.left as f32,
                top: monitor.area.top as f32,
                right: monitor.area.right as f32,
                bottom: monitor.area.bottom as f32,
                dpi: monitor.dpi.max(96),
                primary: monitor.primary,
                label,
                resolution: format!("{width}×{height}"),
            }
        })
        .collect()
}

/// 与 `lumi-dock::manager::choose_monitor` 保持一致的显示器匹配逻辑。
fn resolve_monitor_index(monitors: &[Monitor], bar: &DockBarConfig) -> (Option<usize>, bool) {
    if monitors.is_empty() {
        return (None, false);
    }
    let primary_idx = primary_monitor(monitors)
        .and_then(|primary| monitors.iter().position(|m| m.handle == primary.handle))
        .or(Some(0));

    if let Some(id) = &bar.monitor_device_id {
        if let Some(index) = monitors.iter().position(|monitor| {
            monitor
                .physical_displays
                .iter()
                .any(|display| display.id.eq_ignore_ascii_case(id))
        }) {
            return (Some(index), false);
        }
        return if bar.fallback_primary {
            (primary_idx, true)
        } else {
            (None, false)
        };
    }

    let name = &bar.monitor;
    if name.eq_ignore_ascii_case("primary") {
        return (primary_idx, false);
    }
    if let Some(index) = monitors.iter().position(|monitor| monitor.matches_name(name)) {
        return (Some(index), false);
    }
    if let Ok(one_based) = name.parse::<usize>()
        && let Some(index) = one_based.checked_sub(1)
        && index < monitors.len()
    {
        return (Some(index), false);
    }
    (primary_idx, false)
}

fn edge_label(edge: DockEdge) -> &'static str {
    match edge {
        DockEdge::Bottom => "底部",
        DockEdge::Top => "顶部",
        DockEdge::Left => "左侧",
        DockEdge::Right => "右侧",
        DockEdge::Floating => "自由悬浮",
    }
}

fn hide_mode_label(mode: DockHideMode) -> &'static str {
    match mode {
        DockHideMode::AlwaysVisible => "常驻",
        DockHideMode::AutoHide => "自动避让",
        DockHideMode::AlwaysHide => "自动隐藏",
    }
}

fn compute_layout(raw_screens: &[ScreenRect], summaries: &[DockSummary]) -> DockCanvasLayout {
    let min_x = raw_screens
        .iter()
        .map(|s| s.left)
        .fold(f32::INFINITY, f32::min);
    let min_y = raw_screens
        .iter()
        .map(|s| s.top)
        .fold(f32::INFINITY, f32::min);
    let max_x = raw_screens
        .iter()
        .map(|s| s.right)
        .fold(f32::NEG_INFINITY, f32::max);
    let max_y = raw_screens
        .iter()
        .map(|s| s.bottom)
        .fold(f32::NEG_INFINITY, f32::max);

    let total_w = (max_x - min_x).max(1.0);
    let total_h = (max_y - min_y).max(1.0);

    // 将虚拟桌面整体按真实长宽比缩放到 STAGE_ASPECT 坐标系内，再归一化到 [0, 1]×[0, 1]。
    let avail_w = STAGE_ASPECT * (1.0 - 2.0 * STAGE_PAD_X);
    let avail_h = 1.0 - 2.0 * STAGE_PAD_Y;
    let scale = (avail_w / total_w).min(avail_h / total_h);

    let scaled_w = (total_w * scale) / STAGE_ASPECT;
    let scaled_h = total_h * scale;
    let origin_x = (1.0 - scaled_w) * 0.5;
    let origin_y = (1.0 - scaled_h) * 0.5;

    let selected_monitor = summaries
        .iter()
        .find(|dock| dock.selected)
        .and_then(|dock| dock.monitor_index);

    let multi_monitor = raw_screens.len() > 1;
    let inset_x = if multi_monitor {
        MONITOR_GAP_INSET / STAGE_ASPECT
    } else {
        0.0
    };
    let inset_y = if multi_monitor { MONITOR_GAP_INSET } else { 0.0 };

    let mut screens = Vec::with_capacity(raw_screens.len());
    for (idx, screen) in raw_screens.iter().enumerate() {
        let x = origin_x + ((screen.left - min_x) * scale) / STAGE_ASPECT + inset_x;
        let y = origin_y + (screen.top - min_y) * scale + inset_y;
        let width = ((screen.width() * scale) / STAGE_ASPECT - 2.0 * inset_x).max(0.08);
        let height = (screen.height() * scale - 2.0 * inset_y).max(0.18);
        screens.push(DockCanvasScreen {
            label: screen.label.clone().into(),
            resolution: screen.resolution.clone().into(),
            primary: screen.primary,
            active: selected_monitor == Some(idx),
            x,
            y,
            width,
            height,
        });
    }

    // 统计落在同一显示器同一边缘上的 Dock 数量，若重叠则做轻微错位，确保每个 Dock 都可见且可点。
    let mut items = Vec::with_capacity(summaries.len());
    for (idx, dock) in summaries.iter().enumerate() {
        let Some(screen_idx) = dock.monitor_index.filter(|&i| i < screens.len()) else {
            let detail = format!(
                "{} · 显示器离线 · {}",
                dock.edge_label,
                if dock.item_count == 0 {
                    "空容器".into()
                } else {
                    format!("{} 个图标", dock.item_count)
                }
            );
            items.push(DockCanvasItem {
                index: dock.index as i32,
                name: dock.name.clone().into(),
                short_name: dock.short_name.clone().into(),
                edge_label: dock.edge_label.into(),
                detail: detail.into(),
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 0.0,
                vertical: false,
                selected: dock.selected,
                offline: true,
                auto_hide: dock.auto_hide,
                locked: dock.locked,
                dot_count: dock.item_count.clamp(1, 5) as i32,
            });
            continue;
        };

        let screen = &screens[screen_idx];
        let raw_screen = &raw_screens[screen_idx];
        let vertical = matches!(dock.edge, DockEdge::Left | DockEdge::Right);

        // 同屏同边计数（仅对停靠边缘生效，悬浮按各自坐标放置）。
        let stack_rank = if matches!(dock.edge, DockEdge::Floating) {
            0
        } else {
            summaries[..idx]
                .iter()
                .filter(|other| {
                    other.monitor_index == Some(screen_idx)
                        && other.edge == dock.edge
                        && (other.edge_align - dock.edge_align).abs() < 0.12
                })
                .count()
        };

        let dot_count = dock.item_count.clamp(2, 6);
        let length_ratio = (0.28 + (dot_count as f32) * 0.045).clamp(0.32, 0.56);

        let (pill_w, pill_h) = if vertical {
            let w = (screen.width * 0.115).clamp(0.036, 0.058);
            let h = (screen.height * length_ratio.max(0.42)).clamp(0.24, screen.height * 0.68);
            (w, h)
        } else {
            let w = (screen.width * length_ratio).clamp(0.088, screen.width * 0.72);
            let h = (screen.height * 0.165).clamp(0.115, 0.165);
            (w, h)
        };

        let pad_x = (screen.width * 0.035).clamp(0.008, 0.02);
        let pad_y = (screen.height * 0.055).clamp(0.024, 0.05);
        let top_reserved = (screen.height * 0.19).max(pad_y);
        let stack_step_y = (pill_h + 0.028) * stack_rank as f32;
        let stack_step_x = (pill_w + 0.012) * stack_rank as f32;

        let (mut x, mut y) = match dock.edge {
            DockEdge::Bottom => {
                let travel_x = (screen.width - pill_w - 2.0 * pad_x).max(0.0);
                let px = screen.x + pad_x + travel_x * dock.edge_align;
                let py = screen.y + screen.height - pill_h - pad_y - stack_step_y;
                (px, py)
            }
            DockEdge::Top => {
                let travel_x = (screen.width - pill_w - 2.0 * pad_x).max(0.0);
                let px = screen.x + pad_x + travel_x * dock.edge_align;
                let py = screen.y + top_reserved + stack_step_y;
                (px, py)
            }
            DockEdge::Left => {
                let travel_y = (screen.height - pill_h - top_reserved - pad_y).max(0.0);
                let px = screen.x + pad_x + stack_step_x;
                let py = screen.y + top_reserved + travel_y * dock.edge_align;
                (px, py)
            }
            DockEdge::Right => {
                let travel_y = (screen.height - pill_h - top_reserved - pad_y).max(0.0);
                let px = screen.x + screen.width - pill_w - pad_x - stack_step_x;
                let py = screen.y + top_reserved + travel_y * dock.edge_align;
                (px, py)
            }
            DockEdge::Floating => match dock.position {
                Some([dip_x, dip_y]) => {
                    let dpi_scale = raw_screen.dpi as f32 / 96.0;
                    let norm_x = ((dip_x * dpi_scale) / raw_screen.width()).clamp(0.04, 0.96);
                    let norm_y = ((dip_y * dpi_scale) / raw_screen.height()).clamp(0.16, 0.92);
                    let px = screen.x + norm_x * (screen.width - pill_w).max(0.0);
                    let py = screen.y + norm_y * (screen.height - pill_h).max(0.0);
                    (px, py)
                }
                None => {
                    let px = screen.x + (screen.width - pill_w) * 0.5;
                    let py = screen.y + (screen.height - pill_h) * 0.54;
                    (px, py)
                }
            },
        };

        // 钳制在所属显示器边界内，避免极端堆叠或旧悬浮坐标越界。
        let min_px = screen.x + 0.004;
        let max_px = (screen.x + screen.width - pill_w - 0.004).max(min_px);
        let min_py = screen.y + 0.015;
        let max_py = (screen.y + screen.height - pill_h - 0.015).max(min_py);
        x = x.clamp(min_px, max_px);
        y = y.clamp(min_py, max_py);

        let mut parts = vec![raw_screen.label.clone(), dock.edge_label.into(), dock.hide_label.into()];
        if dock.fallback_on_primary {
            parts.push("临时主屏".into());
        }
        if dock.locked {
            parts.push("已锁定".into());
        }
        let detail = parts.join(" · ");

        items.push(DockCanvasItem {
            index: dock.index as i32,
            name: dock.name.clone().into(),
            short_name: dock.short_name.clone().into(),
            edge_label: dock.edge_label.into(),
            detail: detail.into(),
            x,
            y,
            width: pill_w,
            height: pill_h,
            vertical,
            selected: dock.selected,
            offline: false,
            auto_hide: dock.auto_hide,
            locked: dock.locked,
            dot_count: dot_count.min(5) as i32,
        });
    }

    DockCanvasLayout { screens, items }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_screen(left: f32, top: f32, w: f32, h: f32, primary: bool, label: &str) -> ScreenRect {
        ScreenRect {
            left,
            top,
            right: left + w,
            bottom: top + h,
            dpi: 96,
            primary,
            label: label.into(),
            resolution: format!("{}×{}", w as i32, h as i32),
        }
    }

    fn sample_dock(index: usize, edge: DockEdge, monitor_index: Option<usize>, selected: bool) -> DockSummary {
        DockSummary {
            index,
            name: format!("Dock {}", index + 1),
            short_name: format!("D{}", index + 1),
            edge_label: edge_label(edge),
            hide_label: "常驻",
            edge,
            edge_align: 0.5,
            position: None,
            item_count: 4,
            selected,
            auto_hide: false,
            locked: false,
            monitor_index,
            fallback_on_primary: false,
        }
    }

    #[test]
    fn single_monitor_places_all_five_edges_within_screen_bounds() {
        let screens = vec![sample_screen(0.0, 0.0, 2560.0, 1440.0, true, "主屏")];
        let docks = vec![
            sample_dock(0, DockEdge::Bottom, Some(0), true),
            sample_dock(1, DockEdge::Top, Some(0), false),
            sample_dock(2, DockEdge::Left, Some(0), false),
            sample_dock(3, DockEdge::Right, Some(0), false),
            sample_dock(4, DockEdge::Floating, Some(0), false),
        ];

        let layout = compute_layout(&screens, &docks);
        assert_eq!(layout.screens.len(), 1);
        assert_eq!(layout.items.len(), 5);

        let screen = &layout.screens[0];
        assert!(screen.active);
        for item in &layout.items {
            assert!(!item.offline);
            assert!(item.x >= screen.x && item.x + item.width <= screen.x + screen.width);
            assert!(item.y >= screen.y && item.y + item.height <= screen.y + screen.height);
        }

        // Bottom is lower than Top; Left is to the left of Right.
        assert!(layout.items[0].y > layout.items[1].y);
        assert!(layout.items[2].x < layout.items[3].x);
        assert!(layout.items[2].vertical && layout.items[3].vertical);
        assert!(!layout.items[0].vertical && !layout.items[4].vertical);
    }

    #[test]
    fn dual_monitors_preserve_spatial_order_and_active_screen_highlight() {
        let screens = vec![
            sample_screen(0.0, 0.0, 1920.0, 1080.0, true, "主屏"),
            sample_screen(1920.0, 0.0, 1920.0, 1080.0, false, "副屏"),
        ];
        let docks = vec![
            sample_dock(0, DockEdge::Bottom, Some(0), false),
            sample_dock(1, DockEdge::Right, Some(1), true),
        ];

        let layout = compute_layout(&screens, &docks);
        assert_eq!(layout.screens.len(), 2);
        assert!(layout.screens[0].x < layout.screens[1].x);
        assert!(!layout.screens[0].active);
        assert!(layout.screens[1].active);
        assert!(layout.items[0].x < layout.items[1].x);
    }

    #[test]
    fn duplicate_edge_docks_stack_without_exact_overlap_and_offline_docks_are_flagged() {
        let screens = vec![sample_screen(0.0, 0.0, 1920.0, 1080.0, true, "主屏")];
        let docks = vec![
            sample_dock(0, DockEdge::Bottom, Some(0), true),
            sample_dock(1, DockEdge::Bottom, Some(0), false),
            sample_dock(2, DockEdge::Left, None, false),
        ];

        let layout = compute_layout(&screens, &docks);
        assert!((layout.items[0].y - layout.items[1].y).abs() > 0.05);
        assert!(layout.items[2].offline);
        assert!(layout.items[2].detail.contains("离线"));
    }

    #[test]
    fn desktop_sync_bar_is_labeled_on_dock_canvas() {
        let mut sync_bar = DockBarConfig {
            id: "desktop-sync".into(),
            edge: DockEdge::Right,
            hide_mode: DockHideMode::AutoHide,
            desktop_sync: Some(lumi_core::config::DockDesktopSyncConfig {
                enabled: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        let layout = build_layout(&[DockBarConfig::default(), sync_bar.clone()], 1, &[]);
        assert_eq!(layout.items[0].name.as_str(), "Dock 1");
        assert_eq!(layout.items[1].name.as_str(), "Dock 2 · 桌面联动");
        assert_eq!(layout.items[1].short_name.as_str(), "D2·桌");

        sync_bar.desktop_sync.as_mut().unwrap().enabled = false;
        let disabled = build_layout(&[sync_bar], 0, &[]);
        assert_eq!(disabled.items[0].name.as_str(), "Dock 1");
    }
}
