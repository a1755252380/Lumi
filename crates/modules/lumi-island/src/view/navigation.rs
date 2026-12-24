//! 只映射导航位置，不改动插件页的真实索引、生命周期和点击协议。
use super::*;

pub(super) const GAP: f32 = 8.0;
pub(super) const ACTION_BTN: f32 = 34.0;
pub(super) const ACTION_SPACE: f32 = GAP + ACTION_BTN + GAP + ACTION_BTN;
const HEIGHT: f32 = 34.0;
const BTN_W: f32 = 38.0;
const BTN_H: f32 = 28.0;
const BTN_GAP: f32 = 2.0;
const BAR_PAD_X: f32 = 4.0;
/// 底部为 Dock 预留的总空间：`14px` 下内边距 + `8px` 间距 + `34px` Dock 高度 = `56px`。
pub(super) const FOOTER: f32 = primitives::ISLAND_PAD + GAP + HEIGHT;

pub(super) struct Navigation {
    pub bar: D2D_RECT_F,
    buttons: Vec<(usize, IslandPage, D2D_RECT_F)>,
    rows: Vec<(usize, D2D_RECT_F)>,
    selected: usize,
}

impl Navigation {
    pub fn new(area: D2D_RECT_F, pages: &[IslandPage], selected: usize) -> Self {
        let mut primary = Vec::new();
        let mut extra = Vec::new();
        for (index, &page) in pages.iter().enumerate() {
            match page {
                IslandPage::Empty | IslandPage::Extensions => extra.push(index),
                _ => primary.push((index, page)),
            }
        }
        let count = primary.len() + usize::from(!extra.is_empty());
        // 底栏与右侧操作按钮整体居中，标准按钮 38×28px，窄窗口等比压缩按钮宽。
        let available = (area.right - area.left - ACTION_SPACE).max(80.0);
        let ideal_bar_w =
            count as f32 * BTN_W + (count.saturating_sub(1) as f32) * BTN_GAP + BAR_PAD_X * 2.0;
        let bar_w = available.min(ideal_bar_w);
        let group_w = bar_w + ACTION_SPACE;
        let group_left = area.left + ((area.right - area.left) - group_w) * 0.5;
        let top = area.bottom + GAP;
        let bar = rect(group_left, top, group_left + bar_w, top + HEIGHT);
        let mut rows = Vec::new();
        if let Some(&first) = extra.first() {
            let active = extra.iter().position(|&index| index == selected);
            primary.push((
                if active.is_some() { selected } else { first },
                IslandPage::Extensions,
            ));
            if let Some(position) = active {
                // 窗口随选中项滚动，始终让前后两项可点，包括动态增加的插件。
                let capacity = ((area.bottom - area.top) / 34.0).floor() as usize;
                let start = position
                    .saturating_sub(capacity / 2)
                    .min(extra.len().saturating_sub(capacity));
                for (i, &index) in extra[start..].iter().take(capacity).enumerate() {
                    let y = area.top + 34.0 * i as f32;
                    rows.push((index, rect(area.left, y, area.left + 104.0, y + 30.0)));
                }
            }
        }
        let n = primary.len().max(1);
        let inner_w = (bar.right - bar.left - BAR_PAD_X * 2.0 - (n - 1) as f32 * BTN_GAP).max(1.0);
        let btn_w = (inner_w / n as f32).min(BTN_W);
        let btn_top = bar.top + (HEIGHT - BTN_H) * 0.5;
        let buttons = primary
            .into_iter()
            .enumerate()
            .map(|(i, (index, page))| {
                let left = bar.left + BAR_PAD_X + (btn_w + BTN_GAP) * i as f32;
                (index, page, rect(left, btn_top, left + btn_w, btn_top + BTN_H))
            })
            .collect();
        Self {
            bar,
            buttons,
            rows,
            selected,
        }
    }

    #[allow(dead_code)]
    pub fn actions_right(&self) -> f32 {
        self.bar.right + ACTION_SPACE
    }

    #[allow(dead_code)]
    pub fn inset(&self) -> f32 {
        0.0
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<IslandHit> {
        self.buttons
            .iter()
            .map(|&(i, _, b)| (i, b))
            .find_map(|(i, b)| contains(b, x, y).then_some(IslandHit::PanelPage(i)))
    }

    #[allow(dead_code)]
    pub fn draw_rail(
        &self,
        canvas: &Canvas,
        state: &IslandState,
        p: &Palette,
        pages: &[IslandPage],
    ) -> Result<()> {
        if let Some((_, first)) = self.rows.first() {
            let x = first.right + 10.0;
            canvas.stroke_polyline(&[(x, first.top), (x, self.bar.top - GAP)], 1.0, p.divider)?;
        }
        for &(index, b) in &self.rows {
            let active = index == self.selected;
            let hovered = state.hovered_hit == Some(IslandHit::PanelPage(index));
            if active || hovered {
                let fill = if active {
                    with_alpha(p.blue, 0.26)
                } else {
                    p.chip_hover
                };
                canvas.solid_round_rect(rounded(b, 10.0), fill)?;
            }
            let label = state
                .plugin_tab(index)
                .map_or(pages[index].label(), |tab| tab.title.as_str());
            let ink = if active { p.ink } else { p.ink80 };
            let text = rect(b.left + 12.0, b.top, b.right - 6.0, b.bottom);
            canvas.label_left(label, text, 11.5, ink)?;
        }
        Ok(())
    }

    pub fn draw_bar(&self, canvas: &Canvas, state: &IslandState, p: &Palette) -> Result<()> {
        canvas.solid_round_rect(rounded(self.bar, HEIGHT * 0.5), p.dock_bg)?;
        if let Some((_, _, first)) = self.buttons.first() {
            let step = first.right - first.left + BTN_GAP;
            let dx = state.dock_indicator_pos().clamp(0.0, (self.buttons.len() - 1) as f32) * step;
            let pill = rect(first.left + dx, first.top, first.right + dx, first.bottom);
            draw_indicator(canvas, pill, p)?;
        }

        let bounce = primitives::dock_bounce_scale(state.dock_bounce_progress());
        for &(index, page, b) in &self.buttons {
            let active = index == self.selected;
            let hover = state.hovered_hit == Some(IslandHit::PanelPage(index));
            let x = (b.left + b.right) * 0.5;
            let y = (b.top + b.bottom) * 0.5;
            // 原型使用 17×17 画布和 24×24 的 SVG 坐标，悬停只提亮图标。
            let icon_scale = (17.0 / 24.0) * if active { bounce } else { 1.0 };
            canvas.with_jelly_transform(x, y, icon_scale, icon_scale, 0.0, 0.0, || {
                draw_icon(
                    canvas,
                    x,
                    y,
                    page,
                    if active || hover { p.ink } else { p.ink80 },
                )
            })?;
            if page == IslandPage::Mail && state.otp.is_some() {
                canvas.fill_circle(
                    D2D_POINT_2F {
                        x: x + 12.0,
                        y: y - 7.5,
                    },
                    2.8,
                    p.rose,
                )?;
            }
            if hover && !(active && page == IslandPage::Extensions) {
                let label = match page {
                    IslandPage::Extensions => "插件",
                    IslandPage::Devices => "音频",
                    _ => page.label(),
                };
                let tip = rect(x - 24.0, b.top - 30.0, x + 24.0, b.top - 8.0);
                canvas.solid_round_rect(rounded(tip, 9.0), p.btn_bg)?;
                canvas.label(label, tip, 10.5, p.btn_fg)?;
            }
        }
        Ok(())
    }
}

/// 底部 Dock 选中胶囊：复用通用胶囊外阴影与顶部 1 DIP 内高光（暗色 10px / 亮色 8px 模糊）。
fn draw_indicator(canvas: &Canvas, pill: D2D_RECT_F, p: &Palette) -> Result<()> {
    let shadow_sigma = 5.0 - p.light_t;
    primitives::draw_pill_indicator(
        canvas,
        pill,
        p.dock_pill_bg,
        p.dock_pill_shadow,
        shadow_sigma,
        p.dock_pill_highlight,
    )
}

pub(super) fn draw_settings_icon(canvas: &Canvas, x: f32, y: f32, ink: D2D1_COLOR_F) -> Result<()> {
    // 齿轮的每个齿由凹槽和圆顶组成，沿八个方向重复。
    let outline: [(f32, f32); 97] = std::array::from_fn(|i| {
        let angle = i as f32 * std::f32::consts::TAU / 96.0;
        let r = [11., 10.75, 10.05, 8.82, 8.24, 8.04, 8., 8.04, 8.24, 8.82, 10.05, 10.75][i % 12] * (16.0 / 24.0);
        (x + r * angle.cos(), y + r * angle.sin())
    });
    canvas.stroke_polyline(&outline, 1.2, ink)?;
    canvas.stroke_circle(D2D_POINT_2F { x, y }, 2.0, 1.2, ink)
}

pub(super) fn draw_collapse_icon(canvas: &Canvas, x: f32, y: f32, ink: D2D1_COLOR_F) -> Result<()> {
    canvas.stroke_polyline(&[(x - 4., y - 2.), (x, y + 2.), (x + 4., y - 2.)], 4.0 / 3.0, ink)
}

// 与原型一致的 24 × 24 线性图标，坐标原点为图标中心。
fn draw_icon(canvas: &Canvas, x: f32, y: f32, page: IslandPage, ink: D2D1_COLOR_F) -> Result<()> {
    let line = |points: &[(f32, f32)]| canvas.stroke_polyline(points, 1.9, ink);
    canvas.with_translation(x, y, || match page {
        IslandPage::Companion => {
            for x in [-3.5, 3.5] {
                canvas.fill_circle(D2D_POINT_2F { x, y: -1.5 }, 1.3, ink)?;
            }
            canvas.stroke_polyline(&[(-3., 2.5), (-2., 3.2), (0., 3.55), (2., 3.2), (3., 2.5)], 2., ink)
        }
        IslandPage::Mail => {
            canvas.stroke_round_rect(rounded(rect(-10., -8., 10., 8.), 2.), ink, 1.9)?;
            line(&[(-10., -5.), (-1., 0.7), (0., 1.), (1., 0.7), (10., -5.)])
        }
        IslandPage::Weather => {
            let mut cloud = Vec::with_capacity(35);
            for i in 0..=20 {
                let a = 1.571 + i as f32 * 0.221;
                cloud.push((-3. + 7. * a.cos(), 7. * a.sin()));
            }
            for i in 0..=12 {
                let a = std::f32::consts::PI * (i as f32 / 12. - 0.5);
                cloud.push((5.5 + 4.5 * a.cos(), 2.5 + 4.5 * a.sin()));
            }
            cloud.push((-3., 7.));
            line(&cloud)
        }
        IslandPage::Media => {
            line(&[(-3., 6.), (-3., -7.), (9., -9.), (9., 4.)])?;
            for (x, y) in [(-6., 6.), (6., 4.)] {
                canvas.stroke_circle(D2D_POINT_2F { x, y }, 3., 1.9, ink)?;
            }
            Ok(())
        }
        IslandPage::Workspace => line(&[
            (-8.,8.),(-9.4,7.4),(-10.,6.),(-10.,-6.),(-9.4,-7.4),(-8.,-8.),(-3.,-8.),
            (-1.5,-7.4),(0.,-5.5),(1.5,-5.),(8.,-5.),(9.4,-4.4),(10.,-3.),(10.,6.),
            (9.4,7.4),(8.,8.),(-8.,8.)
        ]),
        IslandPage::Devices => {
            let arc: [(f32,f32); 19] = std::array::from_fn(|i| {
                let a = std::f32::consts::PI * i as f32 / 18.;
                (9. * a.cos(), -9. * a.sin())
            });
            line(&arc)?;
            for dx in [-9., 4.] {
                canvas.stroke_round_rect(rounded(rect(dx, 2., dx+5., 9.), 2.), ink, 1.9)?;
                let side = if dx < 0. { -9. } else { 9. };
                line(&[(side,0.),(side,5.)])?;
            }
            Ok(())
        }
        IslandPage::Quota => {
            let arc: [(f32, f32); 25] = std::array::from_fn(|i| {
                let a = (i as f32 / 24.0 - 0.5) * 4.189;
                (a.sin() * 10.0, 2.0 - a.cos() * 10.0)
            });
            line(&arc)?;
            line(&[(0.,2.),(4.,-2.)])
        }
        _ => {
            for dx in [-9., 2.] {
                for dy in [-9., 2.] {
                    canvas.stroke_round_rect(rounded(rect(dx, dy, dx + 7., dy + 7.), 1.5), ink, 1.9)?;
                }
            }
            Ok(())
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_core::config::Island;

    #[test]
    fn bottom_buttons_and_more_rows_hit_the_original_panel_index() {
        let mut state = IslandState::new(&Island::default());
        state.set_mode(IslandMode::Expanded);
        let (w, h) = state.expanded_size_dips();
        for page in [
            IslandPage::Companion,
            IslandPage::Weather,
            IslandPage::Mail,
            IslandPage::Extensions,
        ] {
            state.select_page(page);
            state.advance(std::time::Duration::from_secs(1));
            let layout = Layout::new(w, h, &state);
            let nav = layout.navigation.as_ref().unwrap();
            assert!(layout.settings.left > nav.bar.right);
            assert!(layout.collapse.right <= w);
            for (button, expected) in [
                (layout.settings, IslandHit::OpenSettings),
                (layout.collapse, IslandHit::ToggleExpand),
            ] {
                let x = (button.left + button.right) * 0.5;
                let y = (button.top + button.bottom) * 0.5;
                assert_eq!(y, (nav.bar.top + nav.bar.bottom) * 0.5);
                assert_eq!(hit_test(w, h, x, y, &state), Some(expected));
            }
            assert!(nav.buttons.iter().any(|&(_, item, _)| item == page));
            for &(i, _, b) in &nav.buttons {
                assert_eq!(
                    hit_test(
                        w,
                        h,
                        (b.left + b.right) * 0.5,
                        (b.top + b.bottom) * 0.5,
                        &state
                    ),
                    Some(IslandHit::PanelPage(i))
                );
            }
        }
    }

    #[test]
    fn expanded_presets_keep_hits_inside_the_body_with_or_without_notch() {
        use lumi_core::config::IslandExpandedSize;
        use std::time::Duration;

        for (size, tier, width, height, notices) in [
            (IslandExpandedSize::Standard, LayoutTier::Standard, 520., 280., 2),
            (IslandExpandedSize::Large, LayoutTier::Large, 680., 344., 3),
            (IslandExpandedSize::ExtraLarge, LayoutTier::ExtraLarge, 820., 400., 3),
        ] {
            for style in ["capsule", "notch"] {
                let config = Island {
                    expanded_size: size,
                    style: style.into(),
                    ..Island::default()
                };
                let mut state = IslandState::new(&config);
                for i in 0..3 {
                    state.show_toast(crate::IslandToast {
                        title: format!("通知 {i}"),
                        detail: String::new(),
                        expires_at: Instant::now(),
                    });
                }
                state.set_mode(IslandMode::Expanded);
                state.select_page(IslandPage::Companion);
                state.advance(Duration::from_secs(1));
                let (w, h) = state.expanded_size_dips();
                let ear = if style == "notch" { EXPANDED_NOTCH_EAR } else { 0.0 };
                assert_eq!((w, h), (width + 2.0 * ear, height));
                let layout = Layout::new(w, h, &state);
                assert_eq!(layout.tier, tier);
                assert_eq!(layout.content.left, ear + 15.0);
                assert_eq!(layout.content.right, w - ear - 15.0);
                let board = dashboard::Board::new(&layout, false);
                let x = (board.robot.left + board.robot.right) * 0.5;
                let y = (board.robot.top + board.robot.bottom) * 0.5 + 26.0;
                assert_eq!(hit_test(w, h, x, y, &state), Some(IslandHit::OpenChat));
                let rows = notice_rows(board.notices, &state, Some(tier));
                assert_eq!(rows.count(), notices);
                for (row, notice) in notice_rows(board.notices, &state, Some(tier)) {
                    assert!(row.top > board.notices.top + 28.0);
                    assert!(row.bottom <= board.notices.bottom);
                    assert_eq!(hit_test(w, h, x, row.top + 10.0, &state), Some(notice.hit()));
                }
                state.select_page(IslandPage::Media);
                state.update_media(Some(lumi_core::event::MediaSessionInfo::default()));
                state.advance(Duration::from_secs(1));
                let media = Layout::new(w, h, &state);
                assert!(media.progress.bottom + 17.0 < media.transport[1].top);
                assert!(media.transport[1].bottom < media.navigation.as_ref().unwrap().bar.top);
                for (button, action) in media.transport.into_iter().zip(MEDIA_HITS) {
                    let x = (button.left + button.right) * 0.5;
                    let y = (button.top + button.bottom) * 0.5;
                    assert_eq!(hit_test(w, h, x, y, &state), Some(action));
                }
            }
        }
    }

    #[test]
    fn dock_indicator_renders_top_highlight_and_soft_drop_shadow() {
        use lumi_render::offscreen::OffscreenSurface;
        use std::time::Duration;

        for light in [false, true] {
            let config = Island::default();
            let mut state = IslandState::new(&config);
            state.set_mode(IslandMode::Expanded);
            state.set_light_mode(light, false);
            state.select_page(IslandPage::Weather);
            state.advance(Duration::from_secs(2));
            let (w, h) = state.expanded_size_dips();
            let layout = Layout::new(w, h, &state);
            let nav = layout.navigation.as_ref().unwrap();
            let &(_, _, active_btn) = nav
                .buttons
                .iter()
                .find(|&&(_, page, _)| page == IslandPage::Weather)
                .unwrap();
            let width = w as u32;
            let height = h as u32;
            let surface = OffscreenSurface::new(width, height).unwrap();
            let mut pixels = vec![0u8; (width * height * 4) as usize];
            let palette = Palette::new(light);
            surface
                .draw_rgba(96, &mut pixels, |canvas| {
                    draw_expanded(canvas, h, &state, &config, &layout, &palette)
                })
                .unwrap();
            let px = |x: f32, y: f32| -> [u8; 4] {
                let i = ((y.round() as usize) * width as usize + x.round() as usize) * 4;
                [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
            };
            let cx = (active_btn.left + active_btn.right) * 0.5;
            // 顶部 1px 内高光应明显亮于胶囊底部内缘（未画整圈白边）。
            let top_edge = px(cx, active_btn.top);
            let bottom_edge = px(cx, active_btn.bottom - 1.0);
            let lum = |c: [u8; 4]| c[0] as i32 + c[1] as i32 + c[2] as i32;
            assert!(
                lum(top_edge) > lum(bottom_edge),
                "light={light}: top={top_edge:?} should be brighter than bottom={bottom_edge:?}"
            );
            // 胶囊下方 2px 处应有蓝色柔影，与非激活按钮下方的纯底栏背景不同。
            let &(_, _, idle_btn) = nav
                .buttons
                .iter()
                .find(|&&(_, page, _)| page == IslandPage::Workspace)
                .unwrap();
            let active_shadow = px(cx, active_btn.bottom + 2.0);
            let idle_below = px((idle_btn.left + idle_btn.right) * 0.5, idle_btn.bottom + 2.0);
            assert_ne!(
                active_shadow, idle_below,
                "light={light}: active pill should cast a drop shadow below the pill"
            );
        }
    }

    #[test]
    fn compact_panel_renders_tabs_during_and_after_switches() {
        use lumi_render::offscreen::OffscreenSurface;
        use std::time::Duration;
        let config = Island::default();
        let mut state = IslandState::new(&config);
        state.set_mode(IslandMode::Expanded);
        state.advance(Duration::from_secs(1));
        let (w, h) = state.expanded_size_dips();
        for dpi in [96, 120, 144, 192] {
            let width = (w * dpi as f32 / 96.).ceil() as u32;
            let height = (h * dpi as f32 / 96.).ceil() as u32;
            let surface = OffscreenSurface::new(width, height).unwrap();
            let mut pixels = vec![0; (width * height * 4) as usize];
            for page in [IslandPage::Companion, IslandPage::Mail, IslandPage::Weather] {
                state.select_page(page);
                for ms in [55, 1000] {
                    state.advance(Duration::from_millis(ms));
                    let layout = Layout::new(w, h, &state);
                    let nav = layout.navigation.as_ref().unwrap();
                    assert!(nav.bar.bottom < h && nav.bar.top > layout.viewport.bottom);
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
                    for &(_, _, b) in &nav.buttons {
                        let x = ((b.left + b.right) * dpi as f32 / 192.) as usize;
                        let y = ((b.top + b.bottom) * dpi as f32 / 192.) as usize;
                        assert!(pixels[(y * width as usize + x) * 4 + 3] > 0);
                    }
                }
            }
        }
    }

    #[test]
    fn overflow_plugin_rows_are_reachable_in_both_directions() {
        let pages = [IslandPage::Extensions; 16];
        for selected in 0..pages.len() {
            let nav = Navigation::new(rect(20., 42., 580., 208.), &pages, selected);
            // 移除旧版左侧边栏后，底栏扩展图标始终映射到当前选中的插件页，且不占用内容区左缩进。
            assert_eq!(nav.inset(), 0.0);
            let &(_, _, b) = nav.buttons.last().unwrap();
            assert_eq!(
                nav.hit((b.left + b.right) * 0.5, (b.top + b.bottom) * 0.5),
                Some(IslandHit::PanelPage(selected))
            );
        }
    }
}
