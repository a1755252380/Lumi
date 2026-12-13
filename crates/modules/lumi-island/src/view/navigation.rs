//! 只映射导航位置，不改动插件页的真实索引、生命周期和点击协议。
use super::*;

const GAP: f32 = 8.0;
pub(super) const ACTION_SPACE: f32 = GAP + 54.0;
const HEIGHT: f32 = 32.0;
pub(super) const FOOTER: f32 = GAP + HEIGHT + 10.0;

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
        // 底栏与右侧操作按钮整体居中，窄窗口只压缩 Tab 间距。
        let available = area.right - area.left - ACTION_SPACE;
        let half = (available.min(count as f32 * 46.0 + 12.0)) * 0.5;
        let center = area.left + available * 0.5;
        let top = area.bottom + GAP;
        let bar = rect(center - half, top, center + half, top + HEIGHT);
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
        let step = (bar.right - bar.left - 12.0) / primary.len().max(1) as f32;
        let buttons = primary
            .into_iter()
            .enumerate()
            .map(|(i, (index, page))| {
                let left = bar.left + 6.0 + step * i as f32;
                (index, page, rect(left, bar.top, left + step, bar.bottom))
            })
            .collect();
        Self {
            bar,
            buttons,
            rows,
            selected,
        }
    }

    pub fn actions_right(&self) -> f32 {
        self.bar.right + ACTION_SPACE
    }

    pub fn inset(&self) -> f32 {
        if self.rows.is_empty() { 0.0 } else { 124.0 }
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<IslandHit> {
        self.buttons
            .iter()
            .map(|&(i, _, b)| (i, b))
            .chain(self.rows.iter().copied())
            .find_map(|(i, b)| contains(b, x, y).then_some(IslandHit::PanelPage(i)))
    }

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
        canvas.solid_round_rect(rounded(self.bar, HEIGHT * 0.5), p.chip)?;
        canvas.stroke_round_rect(rounded(self.bar, HEIGHT * 0.5), p.divider, 1.0)?;
        for &(index, page, b) in &self.buttons {
            let active = index == self.selected;
            let hover = state.hovered_hit == Some(IslandHit::PanelPage(index));
            let x = (b.left + b.right) / 2.0;
            let y = (b.top + b.bottom) / 2.0;
            if active || hover {
                let fill = if active {
                    with_alpha(p.blue, 0.30)
                } else {
                    p.chip_hover
                };
                // 跟随翻页弹簧先拉伸再回弹，命中范围始终固定。
                let remaining = (state.page_offset() - index as f32).abs().min(1.0);
                let wave = if active {
                    -(remaining.sqrt() * std::f32::consts::TAU).sin() * remaining.sqrt()
                } else {
                    0.0
                };
                let half = 17.0 + 4.0 * wave;
                let radius = 12.0 - 1.8 * wave;
                canvas.solid_round_rect(
                    rounded(rect(x - half, y - radius, x + half, y + radius), radius),
                    fill,
                )?;
            }
            canvas.with_jelly_transform(x, y, 0.80, 0.80, 0.0, 0.0, || {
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
                        x: x + 13.0,
                        y: y - 8.0,
                    },
                    3.0,
                    p.rose,
                )?;
            }
            if hover && !(active && page == IslandPage::Extensions) {
                let label = match page {
                    IslandPage::Extensions => "更多",
                    IslandPage::Devices => "设备",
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

// 使用与设备环相同的原生矢量笔画，避免字体回退造成图标缺失。
fn draw_icon(canvas: &Canvas, x: f32, y: f32, page: IslandPage, ink: D2D1_COLOR_F) -> Result<()> {
    let line = |points: &[(f32, f32)]| canvas.stroke_polyline(points, 1.65, ink);
    let dot = |x, y, r| canvas.fill_circle(D2D_POINT_2F { x, y }, r, ink);
    canvas.with_translation(x, y, || match page {
        IslandPage::Companion => {
            for x in [-8.0, 8.0] {
                canvas.solid_round_rect(rounded(rect(x - 1.6, -4.5, x + 1.6, 0.0), 1.6), ink)?;
            }
            line(&[(-4.5, 2.0), (-2.4, 3.5), (0.0, 4.0), (2.4, 3.5), (4.5, 2.0)])
        }
        IslandPage::Mail => {
            canvas.stroke_round_rect(rounded(rect(-9., -6.5, 9., 6.5), 2.5), ink, 1.65)?;
            line(&[(-8.5, -5.), (0., 1.), (8.5, -5.)])
        }
        IslandPage::Weather => {
            let cloud = [
                (-5., 5.),
                (-7., 4.5),
                (-9., 2.5),
                (-9., 0.),
                (-8., -2.),
                (-5., -3.),
                (-4., -5.5),
                (-2., -7.),
                (1., -7.),
                (3.5, -6.),
                (5., -3.5),
                (5., -2.),
                (7., -1.5),
                (9., 0.5),
                (9., 2.5),
                (7., 4.5),
                (5., 5.),
                (-5., 5.),
            ];
            line(&cloud)
        }
        IslandPage::Media => {
            line(&[(-4.0, 5.0), (-4.0, -6.0), (7.0, -8.0), (7.0, 3.0)])?;
            dot(-6.0, 5.5, 2.9)?;
            dot(5.0, 3.5, 2.9)
        }
        IslandPage::Workspace => {
            line(&[
                (-9.0, 5.0),
                (-9.0, -5.0),
                (-8.0, -7.0),
                (-3.0, -7.0),
                (0.0, -4.0),
                (7.0, -4.0),
                (9.0, -2.0),
                (9.0, 5.0),
                (7.0, 7.0),
                (-7.0, 7.0),
                (-9.0, 5.0),
            ])?;
            line(&[(-9.0, -2.0), (8.0, -2.0)])
        }
        IslandPage::Devices => {
            line(&[
                (-8.0, 4.0),
                (-8.0, -1.0),
                (-7.0, -4.5),
                (-4.0, -7.0),
                (0.0, -8.0),
                (4.0, -7.0),
                (7.0, -4.5),
                (8.0, -1.0),
                (8.0, 4.0),
            ])?;
            for x in [-6.0, 6.0] {
                canvas.stroke_round_rect(
                    rounded(rect(x - 2.0, 0.0, x + 2.0, 7.0), 1.8),
                    ink,
                    1.6,
                )?;
            }
            Ok(())
        }
        IslandPage::Quota => {
            let arc: [(f32, f32); 25] = std::array::from_fn(|i| {
                let a = (i as f32 / 24.0 - 0.5) * 4.4;
                (a.sin() * 9.0, 1.0 - a.cos() * 9.0)
            });
            line(&arc)?;
            line(&[arc[0], arc[24]])?;
            line(&[(0.0, 2.0), (5.0, -4.0)])?;
            dot(0.0, 2.0, 1.6)
        }
        _ => {
            for dx in [-8.0, 1.5] {
                for dy in [-8.0, 1.5] {
                    canvas.stroke_round_rect(
                        rounded(rect(dx, dy, dx + 6.5, dy + 6.5), 2.0),
                        ink,
                        1.55,
                    )?;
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
            assert_eq!(!nav.rows.is_empty(), page == IslandPage::Extensions);
            assert!(nav.buttons.iter().any(|&(_, item, _)| item == page));
            for (i, b) in nav
                .buttons
                .iter()
                .map(|&(i, _, b)| (i, b))
                .chain(nav.rows.iter().copied())
            {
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
            for index in selected.saturating_sub(1)..=(selected + 1).min(pages.len() - 1) {
                let &(_, b) = nav.rows.iter().find(|(i, _)| *i == index).unwrap();
                assert_eq!(
                    nav.hit(b.left + 12., b.top + 12.),
                    Some(IslandHit::PanelPage(index))
                );
            }
        }
    }
}
