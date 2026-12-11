use lumi_core::display::to_pixels;
use lumi_island::{DockEdge, SqueezeLevel};
use windows::Win32::Foundation::RECT;

/// 进入全挤压前距停靠边的最小剩余空间（DIP）。
/// 若窗口无处侧移避让，但距停靠边仍有 >= 16 DIP 空间，则先进入半挤压过渡态。
const FULL_SQUEEZE_CLEARANCE_DIPS: f32 = 16.0;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Avoidance {
    #[default]
    Clear,
    Near,
    Shifted(i32),
    HalfSqueezed,
    Covered,
}

impl Avoidance {
    pub(super) fn for_interaction(self, can_shift: bool, can_squeeze: bool) -> Self {
        if self.is_squeezed() {
            if can_squeeze { self } else { Self::Clear }
        } else if can_shift {
            self
        } else {
            Self::Clear
        }
    }

    pub(super) fn is_squeezed(self) -> bool {
        matches!(self, Self::HalfSqueezed | Self::Covered)
    }

    pub(super) fn squeeze_level(self) -> Option<SqueezeLevel> {
        match self {
            Self::HalfSqueezed => Some(SqueezeLevel::Half),
            Self::Covered => Some(SqueezeLevel::Full),
            _ => None,
        }
    }

    /// 顶部停靠三段式避让判定：
    /// 1. 窗口靠近但未进入岛体高度带 → `Near`（警惕）
    /// 2. 窗口进入岛体高度带且顶部有横向空隙 → `Shifted`（侧移让位）
    /// 3. 顶部无横向空隙但距屏幕顶边仍有空隙（>= 16 DIP）→ `HalfSqueezed`（半挤压）
    /// 4. 窗口贴顶或最大化（距顶边 < 16 DIP）→ `Covered`（全挤压）
    pub(super) fn resolve_top_windows(
        island: RECT,
        monitor: RECT,
        windows: &[RECT],
        dpi: u32,
    ) -> Self {
        let occupied = top_occupied_intervals(island, monitor, windows);
        match Self::resolve_top(island, monitor, &occupied, dpi) {
            Self::Clear => {
                let near_gap = to_pixels(24.0, dpi);
                let approaching = windows.iter().any(|window| {
                    overlaps(monitor, *window, 0) && overlaps(island, *window, near_gap)
                });
                if approaching {
                    Self::Near
                } else {
                    Self::Clear
                }
            }
            Self::Covered => {
                const TOP_CLEARANCE_PX: i32 = 3;
                let blocking_top = windows
                    .iter()
                    .filter(|window| {
                        window.top < island.bottom + TOP_CLEARANCE_PX
                            && window.bottom > monitor.top
                            && window.left.max(monitor.left) < island.right
                            && window.right.min(monitor.right) > island.left
                    })
                    .map(|window| window.top)
                    .min();
                let available_depth = blocking_top
                    .map(|top| (top - monitor.top).max(0))
                    .unwrap_or(0);
                if available_depth >= to_pixels(FULL_SQUEEZE_CLEARANCE_DIPS, dpi) {
                    Self::HalfSqueezed
                } else {
                    Self::Covered
                }
            }
            other => other,
        }
    }
    pub(super) fn resolve_top(
        island: RECT,
        monitor: RECT,
        occupied: &[(i32, i32)],
        dpi: u32,
    ) -> Self {
        if !occupied
            .iter()
            .any(|&(left, right)| left < island.right && right > island.left)
        {
            return Self::Clear;
        }

        let width = island.right - island.left;
        let gap = to_pixels(14.0, dpi);
        let mut free_left = monitor.left;
        let mut best = None;
        for (left, right) in occupied
            .iter()
            .copied()
            .chain([(monitor.right, monitor.right)])
        {
            let first = free_left + gap;
            let last = left - gap - width;
            if first <= last {
                let offset = island.left.clamp(first, last) - island.left;
                if best.is_none_or(|current: i32| offset.abs() < current.abs()) {
                    best = Some(offset);
                }
            }
            free_left = right;
        }
        best.map_or(Self::Covered, Self::Shifted)
    }

    pub(super) fn resolve(
        self,
        island: RECT,
        monitor: RECT,
        window: RECT,
        edge: DockEdge,
        dpi: u32,
    ) -> Self {
        if !overlaps(monitor, window, 0) || !overlaps(island, window, to_pixels(24.0, dpi)) {
            return Self::Clear;
        }

        let holding = matches!(self, Self::Shifted(_) | Self::HalfSqueezed | Self::Covered);
        let clearance = to_pixels(if holding { 12.0 } else { 6.0 }, dpi);
        if !overlaps(island, window, clearance) {
            return Self::Near;
        }

        let horizontal = matches!(edge, DockEdge::Top | DockEdge::Bottom);
        let axis = |rect: RECT| {
            if horizontal {
                (rect.left, rect.right)
            } else {
                (rect.top, rect.bottom)
            }
        };
        let (start, end) = axis(island);
        let (first, last) = axis(monitor);
        let (obstacle_start, obstacle_end) = axis(window);
        let gap = to_pixels(14.0, dpi);
        let before = obstacle_start - end - gap;
        let after = obstacle_end - start + gap;
        let before = (start + before >= first + gap).then_some(before);
        let after = (end + after <= last - gap).then_some(after);
        let offset = match (before, after) {
            (Some(before), Some(after)) => Some(match self {
                Self::Shifted(offset) if offset < 0 => before,
                Self::Shifted(_) => after,
                _ if -before <= after => before,
                _ => after,
            }),
            (before, after) => before.or(after),
        };
        if let Some(offset) = offset {
            return Self::Shifted(offset);
        }
        let available_depth = match edge {
            DockEdge::Top => (window.top - monitor.top).max(0),
            DockEdge::Bottom => (monitor.bottom - window.bottom).max(0),
            DockEdge::Left => (window.left - monitor.left).max(0),
            DockEdge::Right => (monitor.right - window.right).max(0),
        };
        if available_depth >= to_pixels(FULL_SQUEEZE_CLEARANCE_DIPS, dpi) {
            Self::HalfSqueezed
        } else {
            Self::Covered
        }
    }

    pub(super) fn layout_monitor(self, mut monitor: RECT, edge: DockEdge) -> RECT {
        if let Self::Shifted(offset) = self {
            match edge {
                DockEdge::Top | DockEdge::Bottom => {
                    monitor.left += offset;
                    monitor.right += offset;
                }
                DockEdge::Left | DockEdge::Right => {
                    monitor.top += offset;
                    monitor.bottom += offset;
                }
            }
        }
        monitor
    }

    pub(super) fn clamped_layout_monitor(
        self,
        monitor: RECT,
        island: RECT,
        edge: DockEdge,
    ) -> RECT {
        let Self::Shifted(offset) = self else {
            return monitor;
        };
        let clamped = match edge {
            DockEdge::Top | DockEdge::Bottom => {
                let min_offset = monitor.left - island.left;
                let max_offset = monitor.right - island.right;
                offset.clamp(min_offset.min(max_offset), min_offset.max(max_offset))
            }
            DockEdge::Left | DockEdge::Right => {
                let min_offset = monitor.top - island.top;
                let max_offset = monitor.bottom - island.bottom;
                offset.clamp(min_offset.min(max_offset), min_offset.max(max_offset))
            }
        };
        Self::Shifted(clamped).layout_monitor(monitor, edge)
    }
}

/// 提示胶囊放不下时，优先保留可侧移的待机胶囊，避免提示把岛体带回屏幕中央。
pub(super) fn resolve_peek_avoidance(
    peek: RECT,
    standby: RECT,
    can_squeeze: bool,
    resolve: impl Fn(RECT) -> Avoidance,
) -> (Avoidance, bool) {
    let peek_avoidance = resolve(peek);
    if peek_avoidance.is_squeezed() {
        let standby_avoidance = resolve(standby);
        if matches!(standby_avoidance, Avoidance::Shifted(_))
            || (!can_squeeze && !standby_avoidance.is_squeezed())
        {
            return (standby_avoidance, true);
        }
    }
    (peek_avoidance, false)
}

pub(super) fn top_occupied_intervals(
    island: RECT,
    monitor: RECT,
    windows: &[RECT],
) -> Vec<(i32, i32)> {
    const TOP_CLEARANCE_PX: i32 = 3;
    let mut intervals: Vec<_> = windows
        .iter()
        .filter(|window| {
            window.top < island.bottom + TOP_CLEARANCE_PX && window.bottom > monitor.top
        })
        .filter_map(|window| {
            let left = window.left.max(monitor.left);
            let right = window.right.min(monitor.right);
            (left < right).then_some((left, right))
        })
        .collect();
    intervals.sort_unstable();

    let mut merged: Vec<(i32, i32)> = Vec::new();
    for (left, right) in intervals {
        if let Some(previous) = merged.last_mut()
            && left <= previous.1
        {
            previous.1 = previous.1.max(right);
        } else {
            merged.push((left, right));
        }
    }
    merged
}

fn overlaps(a: RECT, b: RECT, gap: i32) -> bool {
    a.left - gap < b.right
        && a.right + gap > b.left
        && a.top - gap < b.bottom
        && a.bottom + gap > b.top
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn peek_keeps_standby_shift_when_the_gap_is_too_narrow() {
        let monitor = rect(0, 0, 1000, 800);
        let standby = rect(448, 0, 552, 36);
        let peek = rect(309, 0, 691, 40);
        let windows = [rect(200, 0, 800, 680)];
        let resolve = |bounds| Avoidance::resolve_top_windows(bounds, monitor, &windows, 96);

        assert_eq!(resolve(peek), Avoidance::Covered);
        let shifted = resolve(standby);
        assert!(matches!(shifted, Avoidance::Shifted(_)));
        assert_eq!(resolve_peek_avoidance(peek, standby, false, resolve), (shifted, true));
        assert_eq!(resolve_peek_avoidance(peek, standby, true, resolve), (shifted, true));

        let narrower = [rect(415, 0, 800, 680)];
        let resolve = |bounds| Avoidance::resolve_top_windows(bounds, monitor, &narrower, 96);
        assert!(matches!(resolve(peek), Avoidance::Shifted(_)));
        assert_eq!(resolve_peek_avoidance(peek, standby, false, resolve), (resolve(peek), false));
    }

    #[test]
    fn top_avoidance_is_independent_of_window_order_and_ignores_windows_below_the_band() {
        let monitor = rect(-1000, 0, 0, 800);
        let island = rect(-560, 0, -440, 36);
        let mut windows = [
            rect(-520, 38, -300, 700),
            rect(-350, 0, 100, 700),
            rect(-1000, 39, 0, 700),
            rect(-1000, -800, 0, 0),
        ];
        for _ in 0..6 {
            let occupied = top_occupied_intervals(island, monitor, &windows);
            assert_eq!(occupied, [(-520, 0)]);
            assert_eq!(
                Avoidance::resolve_top(island, monitor, &occupied, 96),
                Avoidance::Shifted(-94)
            );
            windows.rotate_left(1);
        }
        let occupied = top_occupied_intervals(island, monitor, &[rect(-1000, 38, 0, 700)]);
        assert_eq!(
            Avoidance::resolve_top(island, monitor, &occupied, 96),
            Avoidance::Covered
        );
        assert_eq!(
            Avoidance::resolve_top(island, monitor, &[], 96),
            Avoidance::Clear
        );
    }

    #[test]
    fn top_avoidance_uses_a_gap_between_windows() {
        let monitor = rect(0, 0, 1000, 800);
        let island = rect(440, 0, 560, 36);
        let occupied = [(0, 260), (420, 680), (780, 1000)];
        assert_eq!(
            Avoidance::resolve_top(island, monitor, &occupied, 96),
            Avoidance::Shifted(-154)
        );
    }

    #[test]
    fn displaces_along_the_edge_and_restores_after_the_window_leaves() {
        let monitor = rect(-1000, 0, 0, 800);
        let island = rect(-560, 0, -440, 36);
        let window = rect(-520, 38, -200, 700);
        let shifted = Avoidance::Clear.resolve(island, monitor, window, DockEdge::Top, 96);
        assert_eq!(shifted, Avoidance::Shifted(-94));
        assert_eq!(shifted.layout_monitor(monitor, DockEdge::Top).left, -1094);
        assert_eq!(
            shifted.resolve(
                island,
                monitor,
                rect(-520, 76, -200, 700),
                DockEdge::Top,
                96
            ),
            Avoidance::Clear
        );
    }

    #[test]
    fn ignores_windows_on_an_adjacent_monitor_and_keeps_the_selected_side() {
        let monitor = rect(0, 0, 1000, 800);
        let island = rect(440, 0, 560, 36);
        let resolve = |current: Avoidance, window| {
            current.resolve(island, monitor, window, DockEdge::Top, 96)
        };
        assert_eq!(
            resolve(Avoidance::Clear, rect(400, -600, 600, 0)),
            Avoidance::Clear
        );
        assert_eq!(
            resolve(Avoidance::Shifted(174), rect(390, 0, 600, 700)),
            Avoidance::Shifted(174)
        );
    }

    #[test]
    fn detects_nearby_windows_and_falls_back_when_there_is_no_room() {
        let monitor = rect(0, 0, 1000, 800);
        let island = rect(0, 340, 100, 460);
        let avoid = |window| Avoidance::Clear.resolve(island, monitor, window, DockEdge::Left, 144);
        assert_eq!(avoid(rect(110, 0, 800, 800)), Avoidance::Near);
        assert_eq!(avoid(rect(0, 0, 800, 800)), Avoidance::Covered);
        assert_eq!(avoid(rect(0, 260, 800, 390)), Avoidance::Shifted(71));
    }

    #[test]
    fn clamps_shifted_monitor_so_expanded_panel_stays_on_screen() {
        let monitor = rect(0, 0, 1920, 1080);
        let expanded_home = rect(750, 0, 1170, 220);
        let layout =
            Avoidance::Shifted(-820).clamped_layout_monitor(monitor, expanded_home, DockEdge::Top);
        assert_eq!(layout.left, -750);
        assert_eq!(layout.right, 1170);

        let right_layout =
            Avoidance::Shifted(820).clamped_layout_monitor(monitor, expanded_home, DockEdge::Top);
        assert_eq!(right_layout.left, 750);
        assert_eq!(right_layout.right, 2670);
    }

    #[test]
    fn top_avoidance_progresses_through_near_shifted_half_squeezed_and_covered() {
        let monitor = rect(0, 0, 1000, 800);
        let island = rect(440, 12, 560, 48);

        // 1. 远离窗口：Clear
        assert_eq!(
            Avoidance::resolve_top_windows(island, monitor, &[rect(0, 120, 1000, 800)], 96),
            Avoidance::Clear
        );

        // 2. 靠近但未触碰岛体高度带：Near
        assert_eq!(
            Avoidance::resolve_top_windows(island, monitor, &[rect(0, 60, 1000, 800)], 96),
            Avoidance::Near
        );

        // 3. 进入岛体高度带但左侧有空隙：Shifted
        assert_eq!(
            Avoidance::resolve_top_windows(island, monitor, &[rect(480, 0, 1000, 800)], 96),
            Avoidance::Shifted(-94)
        );

        // 4. 占满横向空间，但距屏幕顶边仍有 >= 16 DIP 空隙：HalfSqueezed
        assert_eq!(
            Avoidance::resolve_top_windows(island, monitor, &[rect(0, 26, 1000, 800)], 96),
            Avoidance::HalfSqueezed
        );

        // 5. 贴近屏幕顶边或最大化：Covered（全挤压）
        assert_eq!(
            Avoidance::resolve_top_windows(island, monitor, &[rect(0, 0, 1000, 800)], 96),
            Avoidance::Covered
        );
    }
}
