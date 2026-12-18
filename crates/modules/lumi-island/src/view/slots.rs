use super::*;
use lumi_sdk::slots::{PublishedSlot, SlotContent};

pub(super) fn hit_item(item: &PublishedSlot) -> IslandHit {
    if item.spec.action.is_some() {
        IslandHit::PluginSlot(item.key.clone())
    } else {
        IslandHit::PluginSurface
    }
}

pub(super) fn draw_compact(
    canvas: &Canvas,
    area: D2D_RECT_F,
    content_left: f32,
    compact_font: f32,
    item: &PublishedSlot,
    palette: &Palette,
) -> Result<()> {
    let right = area.right - 8.0;
    let y = area.top + 4.0;
    let left = content_left;
    let detail_font = (compact_font - 1.5).clamp(9.0, 13.0);
    if let SlotContent::Progress { fraction, .. } = item.content
        && item.key.plugin_id == "startup"
        && item.key.address.slot_id == "boot_progress"
    {
        let fraction = fraction.clamp(0.0, 1.0);
        let top = area.top + 1.0;
        let track = area.bottom - 5.0;
        let split = (right - 40.0).max(left);
        canvas.label_left(
            item.content.title(),
            rect(left, top, split, top + 17.0),
            compact_font,
            palette.ink,
        )?;
        canvas.label_right(
            &format!("{:.0}%", fraction * 100.0),
            rect(split, top, right, top + 17.0),
            compact_font,
            palette.accent,
        )?;
        canvas.label_left_regular(
            item.content.detail(),
            rect(left, top + 16.0, right, track),
            detail_font,
            palette.ink80,
        )?;
        canvas.solid_round_rect(
            rounded(rect(left, track, right, track + 3.0), 1.5),
            palette.chip,
        )?;
        // 柔光端点只随实际进度移动，等待期间不增加刷新开销。
        if fraction > 0.0 {
            let end = left + (right - left) * fraction;
            canvas.solid_round_rect(
                rounded(rect(left, track, end, track + 3.0), 1.5),
                palette.accent,
            )?;
            canvas.solid_round_rect(
                rounded(rect(end - 4.0, track - 2.0, end + 4.0, track + 5.0), 3.5),
                with_alpha(palette.accent, 0.25),
            )?;
            canvas.solid_round_rect(
                rounded(rect(end - 2.0, track - 0.5, end + 2.0, track + 3.5), 2.0),
                palette.accent,
            )?;
        }
        return Ok(());
    }
    let detail_bottom = if matches!(item.content, SlotContent::Progress { .. }) {
        area.bottom - 5.0
    } else {
        area.bottom - 2.0
    };
    let title_ink = if matches!(item.content, SlotContent::Notice { .. }) {
        palette.rose
    } else {
        palette.ink
    };
    canvas.label_left(
        item.content.title(),
        rect(left, y, right, y + 15.0),
        compact_font,
        title_ink,
    )?;
    canvas.label_left_regular(
        item.content.detail(),
        rect(left, y + 14.0, right, detail_bottom),
        detail_font,
        palette.muted,
    )?;
    if let SlotContent::Progress { fraction, .. } = item.content {
        let y = area.bottom - 4.0;
        canvas.solid_round_rect(rounded(rect(left, y, right, y + 2.0), 1.0), palette.chip)?;
        if fraction > 0.0 {
            let end = left + (right - left) * fraction;
            canvas.solid_round_rect(rounded(rect(left, y, end, y + 2.0), 1.0), palette.ink80)?;
        }
    }
    Ok(())
}

pub(super) fn notice<'a>(
    state: &'a IslandState,
    layout: &Layout,
) -> Option<(&'a PublishedSlot, D2D_RECT_F)> {
    if matches!(
        state.current_page(),
        IslandPage::Media | IslandPage::Devices
    ) || state.toast.is_some()
        || state.otp.is_some()
        || state.panel_detail.is_some()
    {
        return None;
    }
    let area = layout.content;
    let item = state.slots.preemptive()?;
    Some((
        item,
        rect(
            area.left,
            area.top,
            area.right,
            (area.top + 61.0).min(area.bottom),
        ),
    ))
}

pub(super) fn notice_hit(
    state: &IslandState,
    layout: &Layout,
    x: f32,
    y: f32,
) -> Option<IslandHit> {
    let (item, area) = notice(state, layout)?;
    contains(area, x, y).then(|| hit_item(item))
}

const GAP: f32 = 8.0;
const ROW_HEIGHT: f32 = 116.0;

struct Grid {
    summary: Option<D2D_RECT_F>,
    area: D2D_RECT_F,
    columns: usize,
    rows: usize,
    first: usize,
}

impl Grid {
    fn new(state: &IslandState, content: D2D_RECT_F) -> Self {
        let show_summary = state.slots.queue_item().is_some() || state.slots.grid_cell_count() == 0;
        let summary = state
            .slots
            .summary()
            .filter(|_| show_summary)
            .map(|_| rect(content.left, content.top, content.right, content.top + 55.0));
        let top = summary.map_or(content.top, |summary| summary.bottom + GAP);
        let area = rect(content.left, top, content.right, content.bottom.max(top));
        let columns = (((area.right - area.left + GAP) / 205.0).floor() as usize).clamp(1, 3);
        let rows = (((area.bottom - area.top + GAP) / (ROW_HEIGHT + GAP)).floor() as usize).max(1);
        let max_row = state
            .slots
            .grid_cell_count()
            .div_ceil(columns)
            .saturating_sub(rows);
        let first = state.slots.grid_row().min(max_row) * columns;
        Self {
            summary,
            area,
            columns,
            rows,
            first,
        }
    }

    fn plugin_tab(state: &IslandState, area: D2D_RECT_F, page: usize) -> Self {
        let columns = (((area.right - area.left + GAP) / 205.0).floor() as usize).clamp(1, 3);
        let rows = (((area.bottom - area.top + GAP) / (ROW_HEIGHT + GAP)).floor() as usize).max(1);
        let last = state
            .plugin_tab_items(page)
            .count()
            .div_ceil(columns)
            .saturating_sub(rows);
        Self {
            summary: None,
            area,
            columns,
            rows,
            first: state.plugin_tab_row.min(last) * columns,
        }
    }

    fn tile(&self, index: usize) -> D2D_RECT_F {
        let width = ((self.area.right - self.area.left) - (self.columns - 1) as f32 * GAP)
            / self.columns as f32;
        let x = self.area.left + (index % self.columns) as f32 * (width + GAP);
        let y = self.area.top + (index / self.columns) as f32 * (ROW_HEIGHT + GAP);
        rect(x, y, x + width, y + ROW_HEIGHT)
    }
}

pub(super) fn hit(state: &IslandState, layout: &Layout, x: f32, y: f32) -> Option<IslandHit> {
    let grid = Grid::new(state, layout.content);
    if grid.summary.is_some_and(|area| contains(area, x, y)) {
        return state.slots.summary().map(hit_item);
    }
    if !contains(grid.area, x, y) {
        return None;
    }
    state
        .slots
        .grid()
        .skip(grid.first)
        .take(grid.rows * grid.columns)
        .enumerate()
        .find_map(|(index, item)| contains(grid.tile(index), x, y).then(|| hit_item(item)))
}

pub(super) fn plugin_tab_hit(
    state: &IslandState,
    layout: &Layout,
    x: f32,
    y: f32,
) -> Option<IslandHit> {
    let page = state.panel_page();
    let grid = Grid::plugin_tab(state, layout.content, page);
    if !contains(grid.area, x, y) {
        return None;
    }
    state
        .plugin_tab_items(page)
        .skip(grid.first)
        .take(grid.rows * grid.columns)
        .enumerate()
        .find_map(|(index, item)| contains(grid.tile(index), x, y).then(|| hit_item(item)))
}

pub(super) fn draw_plugin_tab(
    canvas: &Canvas,
    state: &IslandState,
    layout: &Layout,
    palette: &Palette,
    page: usize,
) -> Result<()> {
    let grid = Grid::plugin_tab(state, layout.content, page);
    canvas.with_clip(grid.area, || {
        for (index, item) in state
            .plugin_tab_items(page)
            .skip(grid.first)
            .take(grid.rows * grid.columns)
            .enumerate()
        {
            draw_card(canvas, state, grid.tile(index), item, palette)?;
        }
        Ok(())
    })
}

pub(super) fn wheel(
    width: f32,
    height: f32,
    x: f32,
    y: f32,
    state: &mut IslandState,
    forward: bool,
) -> Option<bool> {
    if state.mode() != IslandMode::Expanded
        || state.current_page() != IslandPage::Extensions
        || (state.page_offset() - state.panel_page() as f32).abs() > 0.08
    {
        return None;
    }
    let (layout, ox, oy) = Layout::expanded_frame(width, height, state);
    let (x, y) = (x - ox, y - oy);
    if state.plugin_tab(state.panel_page()).is_some() {
        let page = state.panel_page();
        let grid = Grid::plugin_tab(state, layout.content, page);
        if !contains(grid.area, x, y) {
            return None;
        }
        let row = grid.first / grid.columns;
        let last = state
            .plugin_tab_items(page)
            .count()
            .div_ceil(grid.columns)
            .saturating_sub(grid.rows);
        state.plugin_tab_row = if forward {
            (row + 1).min(last)
        } else {
            row.saturating_sub(1)
        };
        return Some(row != state.plugin_tab_row);
    }
    let grid = Grid::new(state, layout.content);
    if grid.summary.is_some_and(|area| contains(area, x, y)) && state.slots.queue_item().is_some() {
        return Some(state.slots.step_queue(forward, Instant::now()));
    }
    if contains(grid.area, x, y) && state.slots.grid_cell_count() > 0 {
        return Some(state.slots.scroll_grid(forward, grid.columns, grid.rows));
    }
    None
}

pub(super) fn draw(
    canvas: &Canvas,
    state: &IslandState,
    layout: &Layout,
    palette: &Palette,
) -> Result<()> {
    let grid = Grid::new(state, layout.content);
    if let (Some(area), Some(item)) = (grid.summary, state.slots.summary()) {
        draw_card(canvas, state, area, item, palette)?;
    }
    canvas.with_clip(grid.area, || {
        let visible_cells = state
            .slots
            .grid_cell_count()
            .saturating_sub(grid.first)
            .min(grid.rows * grid.columns);
        let mut items = state.slots.grid().skip(grid.first);
        for index in 0..visible_cells {
            let area = grid.tile(index);
            if let Some(item) = items.next() {
                draw_card(canvas, state, area, item, palette)?;
            } else {
                canvas.solid_round_rect(rounded(area, 11.0), rgb(255, 255, 255))?;
                canvas.stroke_round_rect(
                    rounded(area, 11.0),
                    with_alpha(rgb(22, 29, 42), 0.32),
                    1.0,
                )?;
            }
        }
        if !state.blank_slot_preview
            && grid.summary.is_none()
            && state.slots.grid().next().is_none()
        {
            canvas.label("暂无扩展内容", grid.area, 13.0, palette.muted)?;
        }
        Ok(())
    })
}

pub(super) fn draw_card(
    canvas: &Canvas,
    state: &IslandState,
    area: D2D_RECT_F,
    item: &PublishedSlot,
    palette: &Palette,
) -> Result<()> {
    let hover = state.hovered_hit == Some(IslandHit::PluginSlot(item.key.clone()));
    let fill = if matches!(item.content, SlotContent::Notice { .. }) {
        palette.chip_fill(true)
    } else {
        palette.chip_fill(hover)
    };
    canvas.solid_round_rect(rounded(area, 11.0), fill)?;
    let left = area.left + 10.0;
    let right = area.right
        - if item.spec.action.is_some() {
            28.0
        } else {
            10.0
        };
    canvas.with_clip(area, || {
        canvas.label_left(
            item.content.title(),
            rect(left, area.top + 6.0, right, area.top + 24.0),
            13.0,
            palette.ink,
        )?;
        if item.spec.action.is_some() {
            canvas.label(
                "›",
                rect(right, area.top + 4.0, area.right - 4.0, area.top + 26.0),
                16.0,
                palette.ink80,
            )?;
        }
        let key = &item.key;
        let details: &[String] = match &item.content {
            SlotContent::List { items, .. } => items,
            SlotContent::Salary(snapshot) => std::slice::from_ref(&snapshot.status),
            SlotContent::Badge(_) => &[],
            SlotContent::Metric(item) => {
                canvas.label_left(
                    &format!("{:.2} {}", item.value, item.unit),
                    rect(left, area.top + 26.0, right, area.top + 53.0),
                    18.0,
                    palette.ink,
                )?;
                canvas.label_left_regular(
                    &item.detail,
                    rect(left, area.top + 55.0, right, area.top + 73.0),
                    11.0,
                    palette.muted,
                )?;
                if let Some(rate) = &item.rate {
                    canvas.label_left_regular(
                        &format!(
                            "{:.2} {} / {}s",
                            rate.value, item.unit, rate.interval_seconds
                        ),
                        rect(left, area.top + 73.0, right, area.top + 89.0),
                        10.0,
                        palette.muted,
                    )?;
                }
                if let Some(fraction) = item.progress {
                    draw_level(
                        canvas,
                        rect(left, area.top + 96.0, right, area.top + 101.0),
                        fraction,
                        palette.track,
                        palette.accent,
                    )?;
                }
                &[]
            }
            SlotContent::Ring(item) => {
                let color = item.accent.map_or(palette.accent, |[r, g, b]| rgb(r, g, b));
                dashboard::ring(
                    canvas,
                    left + 22.0,
                    area.top + 56.0,
                    17.0,
                    item.fraction,
                    color,
                    palette.track,
                )?;
                if let Some(icon) = &item.icon {
                    slot_surfaces::draw_icon(
                        canvas,
                        state,
                        key,
                        icon,
                        rect(left + 12.0, area.top + 46.0, left + 32.0, area.top + 66.0),
                        color,
                    )?;
                } else {
                    canvas.label(
                        &format!("{:.0}%", item.fraction * 100.0),
                        rect(left + 5.0, area.top + 43.0, left + 39.0, area.top + 69.0),
                        10.0,
                        color,
                    )?;
                }
                canvas.label_left_regular(
                    &item.detail,
                    rect(left + 52.0, area.top + 43.0, right, area.top + 70.0),
                    11.0,
                    palette.muted,
                )?;
                &[]
            }
            SlotContent::FeedItem(item) => std::slice::from_ref(&item.detail),
            SlotContent::Status { detail, .. }
            | SlotContent::Notice { detail, .. }
            | SlotContent::Progress { detail, .. } => std::slice::from_ref(detail),
        };
        for (index, detail) in details.iter().enumerate() {
            let y = area.top + 27.0 + index as f32 * 17.0;
            canvas.label_left_regular(
                detail,
                rect(left, y, area.right - 10.0, y + 17.0),
                11.0,
                palette.muted,
            )?;
        }
        if let SlotContent::Progress { fraction, .. } = item.content {
            let width = area.right - 10.0 - left;
            let y = area.top + 46.0;
            canvas.solid_round_rect(
                rounded(rect(left, y, left + width, y + 4.0), 2.0),
                palette.chip,
            )?;
            if fraction > 0.0 {
                canvas.solid_round_rect(
                    rounded(rect(left, y, left + width * fraction, y + 4.0), 2.0),
                    palette.ink80,
                )?;
            }
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_sdk::{
        SlotMode, SlotSpec,
        slots::{SlotAddress, SlotKey},
    };

    #[test]
    fn salary_tab_renders_and_keeps_actions_reachable_after_hiding() {
        use lumi_render::offscreen::OffscreenSurface;
        use std::time::Duration;

        let manifest: lumi_sdk::Manifest = serde_json::from_str(include_str!(
            "../../../../plugins/plugin-salary/manifest.json"
        ))
        .unwrap();
        let item = |slot: &str, id: &str, title: &str| {
            let spec = manifest
                .slots
                .iter()
                .find(|s| s.id == slot)
                .unwrap()
                .clone();
            let content = if spec.template == "metric" {
                SlotContent::Metric(lumi_sdk::slots::MetricContent {
                    title: title.into(),
                    detail: "按当前排班估算".into(),
                    value: 12345.67,
                    unit: "元".into(),
                    rate: None,
                    progress: Some(0.5),
                    show_compact: true,
                    revision: 1,
                })
            } else {
                SlotContent::List {
                    title: title.into(),
                    items: vec!["本班次 00:15:00".into()],
                }
            };
            PublishedSlot {
                key: SlotKey {
                    plugin_id: "salary".into(),
                    generation: 1,
                    address: SlotAddress {
                        slot_id: slot.into(),
                        item_id: id.into(),
                    },
                },
                spec,
                content,
                expires: None,
                reaction: None,
            }
        };
        let mut cards = vec![
            item("privacy", "privacy", "点击隐藏收入"),
            item("rest", "rest", "点击开始摸鱼"),
            item("income", "a_day", "今日收入"),
            item("income", "b_month", "本月累计"),
            item("income", "c_year", "本年累计"),
            item("goals", "goals", "今日里程碑"),
            item("summary", "salary", "今日收入"),
        ];
        let config = Island::default();
        let mut state = IslandState::new(&config);
        state.replace_slots(cards.clone(), Instant::now());
        assert!(state.salary.is_some());
        state.set_mode(IslandMode::Expanded);
        let page = state.page_count() - 1;
        assert_eq!(state.plugin_tab(page).unwrap().title, "收入");
        state.select_panel_page(page);
        state.advance(Duration::from_secs(2));
        let (w, h) = state.expanded_size_dips();
        for hidden in [false, true] {
            if hidden {
                cards.truncate(2);
                cards[0] = item("privacy", "privacy", "点击显示收入");
                state.replace_slots(cards.clone(), Instant::now());
                assert!(state.salary.is_none());
                assert_eq!(state.panel_page(), page);
            }
            let layout = Layout::new(w, h, &state);
            let grid = Grid::plugin_tab(&state, layout.content, page);
            let mut actions = Vec::new();
            loop {
                for index in 0..grid.rows * grid.columns {
                    let tile = grid.tile(index);
                    if let Some(IslandHit::PluginSlot(key)) = hit_test(
                        w,
                        h,
                        (tile.left + tile.right) / 2.,
                        (tile.top + tile.bottom) / 2.,
                        &state,
                    ) {
                        actions.push(key.address.slot_id);
                    }
                }
                if wheel(
                    w,
                    h,
                    grid.area.left + 5.,
                    grid.area.top + 5.,
                    &mut state,
                    true,
                ) != Some(true)
                {
                    break;
                }
            }
            assert!(
                actions.iter().any(|id| id == "privacy") && actions.iter().any(|id| id == "rest")
            );
            state.plugin_tab_row = 0;
            for dpi in [96, 120, 144, 192] {
                let width = (w * dpi as f32 / 96.).ceil() as u32;
                let height = (h * dpi as f32 / 96.).ceil() as u32;
                let surface = OffscreenSurface::new(width, height).unwrap();
                let mut pixels = vec![0; (width * height * 4) as usize];
                surface
                    .draw_rgba(dpi, &mut pixels, |canvas| {
                        draw_expanded(
                            canvas,
                            h,
                            &state,
                            &config,
                            &layout,
                            &Palette::new(dpi > 120),
                        )
                    })
                    .unwrap();
                assert!(pixels.chunks_exact(4).any(|p| p[3] != 0));
            }
        }
    }

    #[test]
    fn persistent_slots_stay_expanded_and_compact_notices_have_no_action() {
        let new_item = |id: &str, mode| PublishedSlot {
            key: SlotKey {
                plugin_id: "fixture".into(),
                generation: 3,
                address: SlotAddress {
                    slot_id: id.into(),
                    item_id: "item".into(),
                },
            },
            spec: SlotSpec {
                id: id.into(),
                mode,
                surface: None,
                tab_title: None,
                group: "group".into(),
                priority: 5,
                template: "status".into(),
                action: Some("refresh".into()),
                extra_actions: Vec::new(),
                duration_ms: None,
                ttl_ms: None,
            },
            content: SlotContent::Status {
                title: "Status".into(),
                detail: String::new(),
            },
            expires: None,
            reaction: None,
        };
        let mut weather = new_item("current", SlotMode::Exclusive);
        weather.key.plugin_id = "weather".into();
        let mut quota = new_item("rotation", SlotMode::Queued);
        quota.key.plugin_id = "ai-quota".into();
        let tile = new_item("tile", SlotMode::Grid);
        let mut state = IslandState::new(&Island::default());
        let now = Instant::now();
        state.replace_slots(vec![weather.clone(), quota.clone(), tile.clone()], now);
        assert_eq!(state.mode(), IslandMode::Idle);
        let mut notice = new_item("notice", SlotMode::Preemptive);
        notice.expires = Some(now + std::time::Duration::from_millis(2400));
        state.replace_slots(
            vec![weather.clone(), quota.clone(), tile.clone(), notice],
            now,
        );
        assert_eq!(state.mode(), IslandMode::Peek);
        assert_eq!(
            hit_test(290.0, 36.0, 270.0, 18.0, &state),
            Some(IslandHit::ToggleExpand)
        );
        state.tick_slots(now + std::time::Duration::from_millis(2400));
        assert_eq!(state.mode(), IslandMode::Idle);
        state.set_mode(IslandMode::Expanded);
        state.advance(std::time::Duration::from_secs(1));
        let (w, h) = state.expanded_size_dips();
        let layout = Layout::new(w, h, &state);
        state.select_page(IslandPage::Extensions);
        let bounds = Grid::new(&state, layout.content).tile(0);
        assert_eq!(
            hit(&state, &layout, bounds.left + 12.0, bounds.top + 12.0),
            Some(IslandHit::PluginSlot(tile.key))
        );
    }
}
