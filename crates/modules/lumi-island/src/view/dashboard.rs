use lumi_sdk::{SlotSurface, slots::{RingContent, SlotContent, SlotKey}};
use super::*;
use crate::{quota_windows, salary_fx::milestone_status};
use lumi_sdk::slots::{PublishedSlot, SalarySnapshot};

fn overview_plugins(
    area: D2D_RECT_F,
    _state: &IslandState,
) -> (D2D_RECT_F, Vec<(&'static str, &PublishedSlot, D2D_RECT_F)>) {
    (area, Vec::new())
}

fn draw_overview_plugin(
    canvas: &Canvas,
    state: &IslandState,
    label: &str,
    item: &PublishedSlot,
    area: D2D_RECT_F,
    palette: &Palette,
) -> Result<()> {
    let hover = state.hovered_hit == Some(IslandHit::PluginSlot(item.key.clone()));
    canvas.solid_round_rect(rounded(area, 9.0), palette.chip_fill(hover))?;
    let top = (area.top + area.bottom - 29.0) / 2.0;
    let right = area.right - 8.0;
    let left = area.left + 8.0;
    let title = if label.is_empty() {
        item.content.title().to_owned()
    } else {
        format!("{label} · {}", item.content.title())
    };
    canvas.label_left(&title, rect(left, top, right, top + 15.0), 11.0, palette.ink)?;
    canvas.label_left_regular(
        item.content.detail(),
        rect(left, top + 15.0, right, top + 29.0),
        10.0,
        palette.muted,
    )?;
    if let SlotContent::Progress { fraction, .. } = item.content {
        let y = area.bottom - 3.0;
        if fraction > 0.0 {
            canvas.solid_round_rect(
                rounded(rect(left, y, left + (right - left) * fraction, y + 1.0), 0.5),
                palette.accent,
            )?;
        }
    }
    Ok(())
}

pub(super) struct Board {
    pub(super) robot: D2D_RECT_F,
    pub(super) monitors: D2D_RECT_F,
    pub(super) notices: D2D_RECT_F,
    pub(super) salary: Option<D2D_RECT_F>,
    pub(super) quick_slot: Option<D2D_RECT_F>,
}

impl Board {
    pub(super) fn new(layout: &Layout, salary_configured: bool) -> Self {
        let area = layout.content;
        if layout.navigation.is_some() {
            // 严格 2×2 四象限网格：确保左上角「搭子面板」在三档尺寸下始终占 1/4 面积。
            let gap = 10.0;
            let mid_x = area.left + (area.right - area.left - gap) * 0.5;
            let mid_y = area.top + (area.bottom - area.top - gap) * 0.5;
            let bottom_right = rect(mid_x + gap, mid_y + gap, area.right, area.bottom);
            return Self {
                robot: rect(area.left, area.top, mid_x, mid_y),
                monitors: rect(mid_x + gap, area.top, area.right, mid_y),
                notices: rect(area.left, mid_y + gap, mid_x, area.bottom),
                salary: salary_configured.then_some(bottom_right),
                quick_slot: (!salary_configured).then_some(bottom_right),
            };
        }
        let gap = 12.0;
        let width = area.right - area.left - 2.0 * gap;
        let robot_right = area.left + width * if salary_configured { 0.24 } else { 0.34 };
        let mid_left = robot_right + gap;
        let mid_right = mid_left + width * 0.42;
        let summary_right = if salary_configured {
            mid_right
        } else {
            area.right
        };
        let split = area.top + 75.0;
        Self {
            robot: rect(area.left, area.top, robot_right, area.bottom),
            monitors: rect(mid_left, area.top, summary_right, split),
            notices: rect(mid_left, split + gap, summary_right, area.bottom),
            salary: salary_configured
                .then(|| rect(mid_right + gap, area.top, area.right, area.bottom)),
            quick_slot: None,
        }
    }

    fn quota_bounds(&self, state: &IslandState) -> Option<D2D_RECT_F> {
        if !state.show_quota_tab || !state.quota_enabled {
            return None;
        }
        let area = self.monitors;
        if self.salary.is_some() {
            return Some(rect(area.left, area.top, area.right, area.top + 25.0));
        }
        let devices_visible = state.devices_enabled
            && state.show_device_tab
            && state
                .online_device_summary()
                .any(|device| device.lowest_battery().is_some());
        let right = if devices_visible {
            area.left + (area.right - area.left) * 0.60
        } else {
            area.right
        };
        Some(rect(area.left, area.top, right, area.bottom))
    }
}

pub(super) fn coin_button_rect(area: D2D_RECT_F) -> D2D_RECT_F {
    rect(
        area.right - 58.0,
        area.bottom - 27.0,
        area.right - 9.0,
        area.bottom - 7.0,
    )
}

#[derive(Clone, Copy)]
enum RingIconKind {
    Ai,
    Keyboard,
    Mouse,
    Headset,
    Controller,
    Other,
    Plugin,
}

struct IconRing {
    x: f32,
    y: f32,
    radius: f32,
    label: String,
    content: RingContent,
    plugin_hit: Option<IslandHit>,
    key: Option<SlotKey>,
    kind: RingIconKind,
    opens_quota: bool,
}

fn quota_item(state: &IslandState) -> Option<&QuotaSnapshot> {
    if !state.show_quota_tab || !state.quota_enabled {
        return None;
    }
    state.quota.get(state.quota_page)
}

fn icon_rings(area: D2D_RECT_F, state: &IslandState, tier: Option<LayoutTier>) -> Vec<IconRing> {
    let mut entries = Vec::new();
    if let Some(item) = quota_item(state) {
        let windows = quota_windows::windows(&state.quota, item);
        // 余额与错误状态没有可靠的百分比，不能用满环冒充可用额度。
        if !quota_windows::balance_source(item)
            && let Some(fraction) = quota_windows::percent(windows[0].or(windows[1]).unwrap_or(item), state.quota_show_remaining)
        {
            let metric = if state.quota_show_remaining { "剩余" } else { "已用" };
            entries.push((RingIconKind::Ai, RingContent {
                title: "AI".into(), detail: format!("AI {metric} {:.0}%", fraction * 100.0),
                fraction, icon: None, accent: None,
            }, true, None));
        }
    }
    for slot in state.slots.on_surface(SlotSurface::CompanionRing) {
        if entries.len() >= 3 { break; }
        if let SlotContent::Ring(content) = &slot.content {
            entries.push((RingIconKind::Plugin, content.clone(), false, Some(slot)));
        }
    }
    if state.devices_enabled && state.show_device_tab {
        // 展开面板不受待机态双设备上限约束，优先保留插件插槽。
        let available = 5usize.saturating_sub(entries.len()).min(state.companion_device_limit);
        for device in state.wireless_devices.iter().filter(|d| d.online).take(available) {
            let kind = match device.kind {
                DeviceKind::Keyboard => RingIconKind::Keyboard,
                DeviceKind::Mouse => RingIconKind::Mouse,
                DeviceKind::Headset | DeviceKind::Earbuds => RingIconKind::Headset,
                DeviceKind::Controller => RingIconKind::Controller,
                DeviceKind::Unknown => RingIconKind::Other,
            };
            let level = device.lowest_battery().map(|value| value.percent.min(100));
            let title = level.map_or_else(|| "—".into(), |pct| format!("{pct}%"));
            let detail = format!("{} {title}", device.name);
            entries.push((kind, RingContent {
                title, detail, fraction: f32::from(level.unwrap_or(0)) / 100.0,
                icon: None, accent: None,
            }, false, None));
        }
    }
    let count = entries.len();
    if count == 0 {
        return Vec::new();
    }
    let inset = if tier.is_some() { 8.0 } else { 6.0 };
    let width = (area.right - area.left - 2.0 * inset).max(1.0);
    let spacing = width / count as f32;
    let roomy = area.right - area.left >= 290.0 && area.bottom - area.top >= 84.0;
    let (radius, offset) = match tier {
        Some(LayoutTier::Standard) => (22.0_f32, 9.5),
        Some(_) => (26.0, 15.5),
        None if roomy => (22.0, 9.0),
        None => (match count { 1 => 20.0, 2 => 17.5, _ => 14.5 }, 5.0),
    };
    let radius = radius.min(spacing * 0.42);
    let cy = (area.top + area.bottom) / 2.0 - offset;
    entries
        .into_iter()
        .enumerate()
        .map(|(i, (kind, content, opens_quota, slot))| {
            let label = match kind {
                RingIconKind::Ai => "AI".into(),
                RingIconKind::Keyboard => "键盘".into(),
                RingIconKind::Mouse => "鼠标".into(),
                RingIconKind::Headset => "耳机".into(),
                RingIconKind::Controller => "手柄".into(),
                RingIconKind::Other => "外设".into(),
                RingIconKind::Plugin => content.title.clone(),
            };
            IconRing {
                x: area.left + inset + (i as f32 + 0.5) * spacing,
                y: cy,
                radius,
                label,
                content,
                kind,
                opens_quota,
                plugin_hit: slot.map(slots::hit_item),
                key: slot.map(|slot| slot.key.clone()),
            }
        })
        .collect()
}

fn show_shelf(state: &IslandState) -> bool {
    state.companion_shelf && !state.workspace.files.is_empty()
        && slot_surfaces::recent_notices(state).next().is_none()
}

fn chat_pill_rect(area: D2D_RECT_F) -> D2D_RECT_F {
    let cx = (area.left + area.right) * 0.5;
    let half = ((area.right - area.left) * 0.5 - 4.0).min(98.0);
    let top = (area.top + area.bottom) * 0.5 + 14.5;
    rect(cx - half, top, cx + half, top + 23.0)
}

fn quick_mount_rect(area: D2D_RECT_F) -> D2D_RECT_F {
    rect(area.right - 72.0, area.top + 8.0, area.right - 10.0, area.top + 24.0)
}

fn quick_play_rect(area: D2D_RECT_F) -> D2D_RECT_F {
    let cy = (area.top + area.bottom) * 0.5 + 1.0;
    rect(area.right - 38.0, cy - 14.0, area.right - 10.0, cy + 14.0)
}

fn quick_weather_rect(area: D2D_RECT_F) -> D2D_RECT_F {
    let mid = (area.left + area.right) * 0.52;
    rect(area.left + 10.0, area.bottom - 24.0, mid, area.bottom - 6.0)
}

fn quick_quota_rect(area: D2D_RECT_F) -> D2D_RECT_F {
    let mid = (area.left + area.right) * 0.52;
    rect(mid, area.bottom - 24.0, area.right - 10.0, area.bottom - 6.0)
}

pub(super) fn hit(layout: &Layout, state: &IslandState, x: f32, y: f32) -> Option<IslandHit> {
    let board = Board::new(layout, state.salary.is_some());
    if state.island_icon_nav
        && layout.navigation.is_some()
        && contains(chat_pill_rect(board.robot), x, y)
    {
        return Some(IslandHit::OpenChat);
    }
    if contains(board.robot, x, y) {
        return Some(IslandHit::PokeRobot);
    }
    if contains(board.notices, x, y) {
        if show_shelf(state) {
            return Some(IslandHit::OpenPage(IslandPage::Workspace));
        }
        return recent_notice_hit(board.notices, state, layout.navigation.as_ref().map(|_| layout.tier), x, y);
    }
    if let Some(bounds) = board.salary
        && contains(bounds, x, y)
    {
        if contains(coin_button_rect(bounds), x, y) {
            return Some(IslandHit::SalaryCoinRain);
        }
        return Some(IslandHit::OpenSalarySettings);
    }
    if let Some(bounds) = board.quick_slot
        && contains(bounds, x, y)
    {
        if contains(quick_mount_rect(bounds), x, y) {
            return Some(IslandHit::OpenPage(IslandPage::Extensions));
        }
        if state.media.is_some() && contains(quick_play_rect(bounds), x, y) {
            return Some(IslandHit::MediaPlayPause);
        }
        if state.show_weather_tab && contains(quick_weather_rect(bounds), x, y) {
            return Some(IslandHit::OpenPage(IslandPage::Weather));
        }
        if state.show_quota_tab && contains(quick_quota_rect(bounds), x, y) {
            return Some(IslandHit::OpenPage(IslandPage::Quota));
        }
        return Some(IslandHit::OpenPage(IslandPage::Media));
    }
    if contains(board.monitors, x, y) {
        let (monitors, plugins) = overview_plugins(board.monitors, state);
        if let Some((_, item, _)) = plugins.iter().find(|(_, _, area)| contains(*area, x, y)) {
            return Some(slots::hit_item(item));
        }
        if !contains(monitors, x, y) {
            return None;
        }
        for (index, item) in icon_rings(monitors, state, layout.navigation.as_ref().map(|_| layout.tier)).iter().enumerate() {
            let dx = x - item.x;
            let dy = y - item.y;
            let hit_r = item.radius + 4.5;
            if dx * dx + dy * dy <= hit_r * hit_r {
                if let Some(hit) = &item.plugin_hit { return Some(hit.clone()); }
                return Some(IslandHit::DashboardRing {
                    index,
                    opens_quota: item.opens_quota,
                });
            }
        }
        let wireless = state.show_device_tab.then_some(IslandHit::OpenDevicePage);
        let quota = state.show_quota_tab.then_some(IslandHit::OpenPage(IslandPage::Quota));
        if board
            .quota_bounds(state)
            .is_some_and(|bounds| contains(bounds, x, y))
        {
            return quota;
        }
        return wireless.or(quota);
    }
    None
}

fn row(area: D2D_RECT_F, y: f32, height: f32) -> D2D_RECT_F {
    rect(
        area.left + 10.0,
        area.top + y,
        area.right - 10.0,
        area.top + y + height,
    )
}

fn draw_bento_card(
    canvas: &Canvas,
    area: D2D_RECT_F,
    _radius: f32,
    hover_t: f32,
    palette: &Palette,
    body: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let ease = hover_t * hover_t * (3.0 - 2.0 * hover_t);
    let fill = lerp_color(palette.surface_1, palette.surface_hover, ease * 0.45);
    canvas.solid_round_rect(rounded(area, primitives::CARD_RADIUS), fill)?;
    body()
}

pub(super) fn ring(
    canvas: &Canvas,
    x: f32,
    y: f32,
    radius: f32,
    fraction: f32,
    ink: D2D1_COLOR_F,
    track: D2D1_COLOR_F,
) -> Result<()> {
    let stroke = if radius >= 28.0 {
        8.0
    } else if radius == 26.0 {
        5.0
    } else if radius > 16.0 {
        3.6
    } else if radius > 11.0 {
        3.0
    } else {
        2.4
    };
    canvas.stroke_round_rect(
        rounded(rect(x - radius, y - radius, x + radius, y + radius), radius),
        track,
        stroke,
    )?;
    if fraction > 0.0 {
        let mut points = [(0.0, 0.0); 65];
        let max_seg = if radius >= 28.0 { 64.0 } else { 32.0 };
        let segments = (max_seg * fraction).ceil().clamp(1.0, max_seg) as usize;
        for (index, point) in points[..=segments].iter_mut().enumerate() {
            let angle = std::f32::consts::TAU * fraction * index as f32 / segments as f32;
            *point = (x + radius * angle.sin(), y - radius * angle.cos());
        }
        canvas.stroke_polyline(&points[..=segments], stroke, ink)?;
    }
    Ok(())
}

fn draw_ring_icon(canvas: &Canvas, x: f32, y: f32, kind: RingIconKind, color: D2D1_COLOR_F) -> Result<()> {
    match kind {
        RingIconKind::Plugin => Ok(()),
        RingIconKind::Ai => {
            // 4-point sparkle star matching HTML RING_ICONS.ai
            let outer = 6.2;
            let inner = 2.0;
            let points: [D2D_POINT_2F; 8] = std::array::from_fn(|i| {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                let r = if i % 2 == 0 { outer } else { inner };
                D2D_POINT_2F {
                    x: x + a.cos() * r,
                    y: y + a.sin() * r,
                }
            });
            canvas.fill_polygon(&points, color)
        }
        RingIconKind::Headset => {
            canvas.stroke_polyline(&[
                (x - 5.5, y + 3.0), (x - 5.5, y - 1.0), (x - 4.0, y - 4.0),
                (x, y - 5.5), (x + 4.0, y - 4.0), (x + 5.5, y - 1.0), (x + 5.5, y + 3.0),
            ], 1.4, color)?;
            for dx in [-4.5, 4.5] {
                let ear = rect(x + dx - 1.6, y, x + dx + 1.6, y + 5.0);
                canvas.solid_round_rect(rounded(ear, 1.4), color)?;
            }
            Ok(())
        }
        RingIconKind::Controller => {
            canvas.stroke_round_rect(rounded(rect(x - 6.5, y - 4.0, x + 6.5, y + 4.0), 3.0), color, 1.3)?;
            canvas.stroke_polyline(&[(x - 4.5, y), (x - 1.5, y)], 1.2, color)?;
            canvas.stroke_polyline(&[(x - 3.0, y - 1.5), (x - 3.0, y + 1.5)], 1.2, color)?;
            canvas.solid_round_rect(rounded(rect(x + 2.0, y - 1.0, x + 4.0, y + 1.0), 1.0), color)
        }
        RingIconKind::Other => canvas.label("?", rect(x - 6.0, y - 8.0, x + 6.0, y + 8.0), 11.0, color),
        RingIconKind::Keyboard => {
            canvas.stroke_round_rect(
                rounded(rect(x - 6.0, y - 4.0, x + 6.0, y + 4.0), 1.6),
                color,
                1.4,
            )?;
            canvas.stroke_polyline(&[(x - 3.0, y + 1.4), (x + 3.0, y + 1.4)], 1.3, color)
        }
        RingIconKind::Mouse => {
            canvas.stroke_round_rect(
                rounded(rect(x - 3.8, y - 5.5, x + 3.8, y + 5.5), 3.8),
                color,
                1.4,
            )?;
            canvas.stroke_polyline(&[(x, y - 3.2), (x, y - 0.8)], 1.4, color)
        }
    }
}

fn draw_robot_card(
    modern: bool,
    canvas: &Canvas,
    state: &IslandState,
    area: D2D_RECT_F,
    palette: &Palette,
) -> Result<()> {
    let face = || {
        let x = (area.left + area.right) / 2.0 - if modern { 4.0 } else { 0.0 };
        let y = (area.top + area.bottom) / 2.0 - if modern { 12.0 } else { 6.0 };
        let bounce = (state.robot.pose.body_stretch_y - 1.0) * 18.0;
        let stretch = state.robot.pose.body_stretch_y.clamp(0.78, 1.26);
        let tilt = state.robot.pose.eye_offset_x * 0.022;
        let base_scale = if modern { 1.0 } else { 1.48 };
        canvas.with_jelly_transform(
            x,
            y,
            base_scale / stretch.sqrt(),
            base_scale * stretch,
            -tilt,
            tilt,
            || {
                draw_robot_face(canvas, x, y - bounce, state, palette, modern)?;
                if modern {
                    let cy = y - bounce - 7.0;
                    for (dx, height, bend, alpha) in [(22.0, 5.5, 2.25, 1.0), (26.0, 8.5, 3.0, 0.78)] {
                        let arc: [(f32, f32); 13] = std::array::from_fn(|i| {
                            let t = i as f32 / 6.0 - 1.0;
                            (x + dx + bend * (1.0 - t * t), cy + height * t)
                        });
                        canvas.stroke_polyline(&arc, 2.2, with_alpha(rgb(0x38, 0xbd, 0xf8), alpha))?;
                    }
                    canvas.fill_circle(D2D_POINT_2F { x: x + 33.0, y: cy }, 3.4, rgb(0xea, 0x58, 0x0c))?;
                }
                if state.robot.star_time > 0.0 {
                    let phase = 1.0 - state.robot.star_time / 0.7;
                    let opacity = (std::f32::consts::PI * phase).sin() * 0.62;
                    let blush_y = y - bounce + 4.5 + state.robot.pose.eye_offset_y;
                    let face_x = x + state.robot.pose.eye_offset_x;
                    for cheek in [face_x - 15.5, face_x + 15.5] {
                        canvas.solid_round_rect(
                            rounded(
                                rect(cheek - 3.7, blush_y - 1.5, cheek + 3.7, blush_y + 1.5),
                                1.5,
                            ),
                            with_alpha(palette.rose, opacity),
                        )?;
                    }
                }
                Ok(())
            },
        )?;
        stars(canvas, x, y, state)?;
        if modern {
            let pill = chat_pill_rect(area);
            let hover = state.hovered_hit == Some(IslandHit::OpenChat);
            canvas.solid_round_rect(rounded(pill, 12.0), palette.chip_fill(hover))?;
            // 左侧微光状态点
            let dot_x = pill.left + 12.0;
            let dot_y = (pill.top + pill.bottom) / 2.0;
            canvas.fill_circle(D2D_POINT_2F { x: dot_x, y: dot_y }, 3.0, rgb(0x38, 0xbd, 0xf8))?;
            canvas.label_left_regular(
                "跟 Lumi 说点什么…",
                rect(pill.left + 21.0, pill.top, pill.right - 22.0, pill.bottom),
                10.5,
                if hover { palette.ink } else { palette.ink80 },
            )?;
            canvas.label(
                "↗",
                rect(pill.right - 21.0, pill.top, pill.right - 6.0, pill.bottom),
                10.0,
                if hover { palette.accent } else { palette.muted },
            )?;
            return Ok(());
        }
        canvas.label(
            "戳一戳小搭子",
            rect(area.left, area.bottom - 28.0, area.right, area.bottom - 5.0),
            10.5,
            palette.muted,
        )
    };
    if modern { face() } else { draw_bento_card(canvas, area, 14.0, state.salary_fx.card_hover[0], palette, face) }
}

fn draw_monitors_card(
    tier: Option<LayoutTier>,
    canvas: &Canvas,
    state: &IslandState,
    area: D2D_RECT_F,
    palette: &Palette,
) -> Result<()> {
    let rings = icon_rings(area, state, tier);
    let draw_rings = || {
        if rings.is_empty() {
            canvas.label_left("额度与电量", row(area, 9.0, 20.0), 11.5, palette.ink)?;
            return canvas.label_left_regular(
                "暂无监控数据",
                row(area, 36.0, 19.0),
                10.5,
                palette.muted,
            );
        }
        for (idx, item) in rings.iter().enumerate() {
            let rh = if let Some(hit) = &item.plugin_hit {
                if state.hovered_hit.as_ref() == Some(hit) && *hit != IslandHit::PluginSurface { 1.0 } else { 0.0 }
            } else { state.salary_fx.ring_hover.get(idx).copied().unwrap_or(0.0) };
            let ease = rh * rh * (3.0 - 2.0 * rh);
            let lift = -3.0 * ease;
            let scale = 1.0 + 0.09 * ease;
            let device = !item.opens_quota && item.key.is_none();
            let percent = (item.content.fraction * 100.0).round() as u8;
            let low = if device {
                item.content.title != "—" && percent < 20
            } else if item.opens_quota && !state.quota_show_remaining {
                item.content.fraction >= 0.80
            } else {
                item.content.fraction <= 0.20
            };
            let pulse = if low {
                0.62 + 0.38 * (state.robot.elapsed * 5.2).sin().abs()
            } else {
                1.0
            };
            let base_color = if device {
                palette.battery_color(percent)
            } else if low {
                palette.rose
            } else if item.opens_quota {
                palette.accent
            } else {
                palette.emerald
            };
            let base_color = item.content.accent.map_or(base_color, |[r,g,b]| rgb(r,g,b));
            let color = with_alpha(base_color, pulse);

            canvas.with_jelly_transform(item.x, item.y, scale, scale, 0.0, 0.0, || {
                canvas.with_translation(0.0, lift, || {
                    ring(
                        canvas,
                        item.x,
                        item.y,
                        item.radius,
                        item.content.fraction,
                        color,
                        palette.track,
                    )?;
                    if let Some(key) = &item.key {
                        let area = rect(item.x - 10.0, item.y - 10.0, item.x + 10.0, item.y + 10.0);
                        if let Some(icon) = &item.content.icon {
                            return slot_surfaces::draw_icon(canvas, state, key, icon, area, color);
                        }
                        return canvas.label(&format!("{:.0}%", item.content.fraction * 100.0), area, 10.0, color);
                    }
                    let ink = if device { palette.ink80 } else { color };
                    draw_ring_icon(canvas, item.x, item.y, item.kind, ink)
                })
            })?;
            if device {
                let half = item.radius + 8.0;
                let top = item.y + item.radius + if tier.is_some() { 10.0 } else { 2.0 };
                let label = rect(item.x - half, top, item.x + half, top + 14.0);
                canvas.label(
                    &item.content.title,
                    label,
                    if item.radius > 20.0 { 11.0 } else { 10.0 },
                    palette.ink,
                )?;
                if tier != Some(LayoutTier::Standard) && area.bottom - area.top >= 96.0 {
                    let sub = rect(item.x - half, top + 13.0, item.x + half, top + 25.0);
                    canvas.label_regular(&item.label, sub, 9.5, palette.muted)?;
                }
            }
        }
        Ok(())
    };
    if state.island_icon_nav && state.expanded_size_dips().1 >= 280.0 && !rings.is_empty() {
        draw_rings()?;
    } else {
        draw_bento_card(canvas, area, 12.0, state.salary_fx.card_hover[1], palette, draw_rings)?;
    }

    // Draw floating hover tooltip pill above hovered ring (outside card scale so it stays crisp)
    for (idx, item) in rings.iter().enumerate() {
        let rh = if let Some(hit) = &item.plugin_hit {
                if state.hovered_hit.as_ref() == Some(hit) && *hit != IslandHit::PluginSurface { 1.0 } else { 0.0 }
            } else { state.salary_fx.ring_hover.get(idx).copied().unwrap_or(0.0) };
        if rh > 0.04 {
            let ease = rh * rh * (3.0 - 2.0 * rh);
            let tip_w = (canvas.label_width_semibold(&item.content.detail, 9.5)? + 14.0).max(42.0).min(area.right - area.left);
            let tip_h = 16.0;
            let tip_x = item.x.max(area.left + tip_w / 2.0).min(area.right - tip_w / 2.0);
            let tip_y = item.y - item.radius - 13.0 + (1.0 - ease) * 4.0;
            let tip_rect = rect(
                tip_x - tip_w / 2.0,
                tip_y - tip_h / 2.0,
                tip_x + tip_w / 2.0,
                tip_y + tip_h / 2.0,
            );
            let tip_bg = if state.light_mode {
                with_alpha(rgb(0x0f, 0x17, 0x2a), 0.94 * ease)
            } else {
                with_alpha(rgb(0x1e, 0x29, 0x3b), 0.96 * ease)
            };
            let tip_fg = with_alpha(rgb(0xf8, 0xfa, 0xfc), ease);
            canvas.solid_round_rect(rounded(tip_rect, tip_h / 2.0), tip_bg)?;
            canvas.label(&item.content.detail, tip_rect, 9.5, tip_fg)?;
        }
    }
    Ok(())
}

pub(super) fn draw(
    canvas: &Canvas,
    state: &IslandState,
    layout: &Layout,
    palette: &Palette,
) -> Result<()> {
    let b = Board::new(layout, state.salary.is_some());
    draw_robot_card(layout.navigation.is_some(), canvas, state, b.robot, palette)?;
    let (monitors, plugins) = overview_plugins(b.monitors, state);
    if monitors.right > monitors.left {
        draw_monitors_card(layout.navigation.as_ref().map(|_| layout.tier), canvas, state, monitors, palette)?;
    }
    for (label, item, area) in plugins {
        draw_overview_plugin(canvas, state, label, item, area, palette)?;
    }

    draw_bento_card(canvas, b.notices, 12.0, state.salary_fx.card_hover[2], palette, || {
        if show_shelf(state) {
            let area = row(b.notices, 0.0, b.notices.bottom - b.notices.top);
            let count = format!("{} 个文件  ›", state.workspace.files.len());
            canvas.label_left("置物架", area, 11.5, palette.ink)?;
            return canvas.label_right(&count, area, 11.0, palette.muted);
        }
        draw_recent_notices(layout.navigation.as_ref().map(|_| layout.tier), canvas, state, b.notices, palette)
    })?;

    if let (Some(bounds), Some(earned)) = (b.salary, state.salary.as_ref()) {
        draw_salary(canvas, state, bounds, palette, earned)?;
    } else if let Some(bounds) = b.quick_slot {
        draw_quick_summary(canvas, state, bounds, palette)?;
    }
    Ok(())
}

/// 概览右下角未挂载收入插件时的内置「快捷速览卡」：正在播放控制 + 天气/AI 摘要 + `+ 挂载插件` 入口。
fn draw_quick_summary(
    canvas: &Canvas,
    state: &IslandState,
    area: D2D_RECT_F,
    palette: &Palette,
) -> Result<()> {
    primitives::draw_soft_card(canvas, area, palette)?;
    let pad = 12.0;
    // 顶部标题与「+ 挂载插件」入口
    let mount = quick_mount_rect(area);
    let mount_hover = state.hovered_hit == Some(IslandHit::OpenPage(IslandPage::Extensions));
    canvas.label_left(
        "快捷速览",
        rect(area.left + pad, area.top + 8.0, mount.left - 4.0, area.top + 24.0),
        10.5,
        palette.ink80,
    )?;
    canvas.solid_round_rect(
        rounded(mount, 8.0),
        if mount_hover { palette.surface_hover } else { palette.surface_2 },
    )?;
    canvas.label(
        "+ 挂载插件",
        mount,
        9.5,
        if mount_hover { palette.ink } else { palette.ink80 },
    )?;

    // 中部：正在播放控制
    let play = quick_play_rect(area);
    let cy = (play.top + play.bottom) * 0.5;
    let half = 18.0;
    let cover = rect(area.left + pad, cy - half, area.left + pad + half * 2.0, cy + half);
    album_cover(true, canvas, cover, 12.0, state)?;
    let (title, sub) = if let Some(media) = state.media.as_ref() {
        let src = if media.source_app.is_empty() {
            media.artist.clone()
        } else {
            let (name, _) = player_badge_info(&media.source_app);
            if media.artist.is_empty() {
                name
            } else {
                format!("{} · {name}", media.artist)
            }
        };
        (media.title.as_str(), src)
    } else {
        ("暂无正在播放", "点击打开音乐面板".into())
    };
    let meta_left = cover.right + 8.0;
    let meta_right = play.left - 6.0;
    canvas.label_left(
        title,
        rect(meta_left, cy - 15.0, meta_right, cy + 1.0),
        11.5,
        palette.ink,
    )?;
    canvas.label_left_regular(
        &sub,
        rect(meta_left, cy + 1.0, meta_right, cy + 15.0),
        9.5,
        palette.muted,
    )?;
    let play_hover = state.hovered_hit == Some(IslandHit::MediaPlayPause);
    let play_bg = if state.media.is_some() {
        if play_hover { palette.accent } else { palette.btn_bg }
    } else {
        palette.surface_2
    };
    let play_fg = if state.media.is_some() { palette.btn_fg } else { palette.muted };
    canvas.solid_round_rect(rounded(play, 14.0), play_bg)?;
    if is_playing(state) {
        pause_bars(canvas, (play.left + play.right - 8.0) * 0.5, cy, 3.0, 10.0, play_fg)?;
    } else {
        let pcx = (play.left + play.right) * 0.5 + 1.0;
        canvas.fill_polygon(
            &[
                D2D_POINT_2F { x: pcx - 4.0, y: cy - 4.5 },
                D2D_POINT_2F { x: pcx + 4.5, y: cy },
                D2D_POINT_2F { x: pcx - 4.0, y: cy + 4.5 },
            ],
            play_fg,
        )?;
    }

    // 底部：天气摘要 + AI 额度摘要
    let w_rect = quick_weather_rect(area);
    let q_rect = quick_quota_rect(area);
    let weather_text = state
        .weather
        .as_ref()
        .map(|w| format!("{} {:.0}° {}", w.city, w.temp_c, w.condition))
        .unwrap_or_else(|| "天气 · 点击查看".into());
    let quota_text = quota_item(state)
        .and_then(|item| {
            let windows = quota_windows::windows(&state.quota, item);
            let target = windows[0].or(windows[1]).unwrap_or(item);
            quota_windows::percent(target, state.quota_show_remaining).map(|f| {
                let tag = if state.quota_show_remaining { "剩" } else { "用" };
                format!("AI {tag} {:.0}%", f * 100.0)
            })
        })
        .unwrap_or_else(|| "AI 额度".into());
    canvas.label_left_regular(&weather_text, w_rect, 10.0, palette.ink80)?;
    canvas.label_right(&quota_text, q_rect, 10.0, palette.accent)?;
    Ok(())
}

fn draw_salary(
    canvas: &Canvas,
    state: &IslandState,
    area: D2D_RECT_F,
    palette: &Palette,
    earned: &SalarySnapshot,
) -> Result<()> {

    let gold = gold_color(state.light_mode);
    let gold_soft = if state.light_mode {
        rgba(0.851, 0.467, 0.024, 0.13)
    } else {
        rgba(0.984, 0.749, 0.141, 0.16)
    };
    let unit = if earned.per_minute {
        "m"
    } else {
        "s"
    };
    let (reached, next_ms, _) = milestone_status(earned.amount);
    let ms_label = if let Some(idx) = reached {
        let m = crate::salary_fx::MILESTONES[idx];
        format!("已解锁 {} {}", m.icon, m.name)
    } else {
        format!("目标 {} {}", next_ms.icon, next_ms.name)
    };
    let rate_text = format!("+¥{:.3}/{unit}", earned.rate);
    let pct_text = format!("班次 {:.0}%", earned.progress * 100.0);

    draw_bento_card(canvas, area, 12.0, state.salary_fx.card_hover[3], palette, || {
        // 横向工资卡把统计口径与金额放左侧，右侧展示班次和计薪状态；紧凑卡将进度条置于卡片中部。
        let wide = area.right - area.left > 280.0;
        let middle = (area.left + area.right) / 2.0;
        let height = area.bottom - area.top;
        let compact = !wide && height < 124.0;
        let title_row = row(area, if wide { height * 0.10 } else { 8.0 }, if compact { 16.0 } else { 17.0 });
        let title = if state.salary_title.is_empty() { "碎银几两" } else { &state.salary_title };
        canvas.label_left(title, title_row, 10.5, palette.ink)?;
        if earned.rate > 0.0 {
            let rate_w = (canvas.label_width_semibold(&rate_text, 9.0)? + 10.0).min(68.0);
            let rate_pill = rect(title_row.right - rate_w, title_row.top, title_row.right, title_row.bottom);
            canvas.solid_round_rect(rounded(rate_pill, 8.5), gold_soft)?;
            canvas.label(&rate_text, rate_pill, 9.0, gold)?;
        }

        // Main rolling odometer
        let odo_bounds = if wide {
            rect(title_row.left, title_row.bottom, middle - 10.0, area.bottom - 21.0)
        } else if compact {
            row(area, 26.0, 30.0)
        } else {
            row(area, 30.0, 32.0)
        };
        let odo_font = if compact { 22.0 } else { 23.0 };
        draw_odometer(canvas, state, earned.amount, odo_bounds, odo_font, gold, false)?;

        // Gold gradient work progress bar（置于卡片中部，避免紧贴或溢出卡片底边）
        let mut bar = row(
            area,
            if wide {
                height * 0.56
            } else if compact {
                62.0
            } else {
                69.0
            },
            4.5,
        );
        if wide { bar.left = middle; }
        canvas.solid_round_rect(rounded(bar, 2.25), palette.track)?;
        let fill_w = (bar.right - bar.left) * earned.progress.clamp(0.0, 1.0);
        if fill_w > 1.0 {
            let fill_rect = rect(bar.left, bar.top, bar.left + fill_w, bar.bottom);
            canvas.linear_round_rect(
                rounded(fill_rect, 2.25),
                D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: fill_rect.left, y: fill_rect.top },
                    endPoint: D2D_POINT_2F { x: fill_rect.right, y: fill_rect.top },
                },
                &[
                    D2D1_GRADIENT_STOP { position: 0.0, color: rgb(0xf5, 0x9e, 0x0b) },
                    D2D1_GRADIENT_STOP { position: 0.55, color: rgb(0xfd, 0xe6, 0x8a) },
                    D2D1_GRADIENT_STOP { position: 1.0, color: rgb(0xfb, 0xbf, 0x24) },
                ],
            )?;
        }

        // Milestone & percentage / bottom row
        let btn = coin_button_rect(area);
        if compact {
            // 紧凑标准档：底部左侧显示解锁里程碑，右侧放置「撒金币」按钮，互不遮挡。
            let ms_box = rect(title_row.left, btn.top, btn.left - 6.0, btn.bottom);
            canvas.label_left_regular(&ms_label, ms_box, 9.5, palette.muted)?;
        } else {
            let mut ms_row = row(area, if wide { height * 0.37 } else { 80.0 }, 16.0);
            if wide { ms_row.left = middle; }
            canvas.label_left_regular(&ms_label, rect(ms_row.left, ms_row.top, ms_row.right - 56.0, ms_row.bottom), 9.5, palette.muted)?;
            canvas.label_right(&pct_text, ms_row, 9.5, palette.muted)?;

            let countdown_box = rect(title_row.left, btn.top, btn.left - 5.0, btn.bottom);
            canvas.label_left_regular(&earned.status, countdown_box, 9.5, palette.muted)?;
        }

        let mh = state.salary_fx.coin_button_hover;
        let btn_scale = 1.0 + 0.06 * (mh * mh * (3.0 - 2.0 * mh));
        let bx = (btn.left + btn.right) / 2.0;
        let by = (btn.top + btn.bottom) / 2.0;
        canvas.with_jelly_transform(bx, by, btn_scale, btn_scale, 0.0, 0.0, || {
            canvas.linear_round_rect(
                rounded(btn, 10.0),
                D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: btn.left, y: btn.top },
                    endPoint: D2D_POINT_2F { x: btn.right, y: btn.bottom },
                },
                &[
                    D2D1_GRADIENT_STOP { position: 0.0, color: rgb(0xf5, 0x9e, 0x0b) },
                    D2D1_GRADIENT_STOP { position: 1.0, color: rgb(0xfb, 0xbf, 0x24) },
                ],
            )?;
            canvas.label("撒金币", btn, 9.5, rgb(0x0f, 0x17, 0x2a))
        })?;

        if let Some(shimmer) = state.salary_fx.shimmer {
            draw_shimmer(canvas, area, 12.0, shimmer)?;
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_core::event::{DeviceTransport, WirelessDevice};

    #[test]
    fn companion_devices_and_shelf_follow_their_settings() {
        let mut config = Island::default();
        let mut state = IslandState::new(&config);
        state.devices_enabled = true;
        state.toggle_expand();
        state.workspace.files.push("file.txt".into());
        state.workspace_clipboard = true;
        let area = rect(0.0, 0.0, 190.0, 75.0);
        for index in 0..5 {
            state.wireless_devices.push(WirelessDevice {
                id: index.to_string(),
                name: "耳机".into(),
                kind: DeviceKind::Headset,
                transport: DeviceTransport::Bluetooth,
                online: index != 0,
                battery: None,
                left: None,
                right: None,
                case: None,
            });
        }
        let rings = icon_rings(area, &state, None);
        assert_eq!(rings.len(), 4);
        assert_eq!(rings[0].content.title, "—");
        assert!(show_shelf(&state));
        state.select_page(IslandPage::Workspace);
        assert!(!state.workspace_clipboard);
        config.companion_device_limit = 2;
        config.companion_shelf = false;
        state.apply_timing(&config);
        assert_eq!(icon_rings(area, &state, None).len(), 2);
        assert!(!show_shelf(&state));
    }
}
