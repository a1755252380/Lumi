//! 灵动岛展开面板统一设计原语：三档响应式断点、同心圆角卡片、扁平列表行与滑动分段胶囊。
#![allow(dead_code)]

use super::*;

/// 外壳圆角（与原型 `--island-radius: 28px` 对齐）。
pub const ISLAND_RADIUS: f32 = 28.0;
/// 外壳内边距（与原型 `--island-pad: 14px` 对齐）。
pub const ISLAND_PAD: f32 = 14.0;
/// 内部子卡片圆角（同心圆角：`28 - 14 = 14px`）。
pub const CARD_RADIUS: f32 = ISLAND_RADIUS - ISLAND_PAD;
/// 扁平列表行圆角（`10px`）。
pub const ROW_RADIUS: f32 = 10.0;

/// 基于可用内容区尺寸计算的三档响应式布局断点。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutTier {
    Standard,
    Large,
    ExtraLarge,
}

impl LayoutTier {
    /// 扣除底部导航栏高度（`42px`）与上下内边距（`28px`）后判定布局档位。
    pub fn from_dimensions(width: f32, total_height: f32, show_dock: bool) -> Self {
        let dock_h = if show_dock { 42.0 } else { 0.0 };
        let content_h = total_height - dock_h - (ISLAND_PAD * 2.0);
        if width >= 780.0 && content_h >= 310.0 {
            Self::ExtraLarge
        } else if width >= 640.0 && content_h >= 245.0 {
            Self::Large
        } else {
            Self::Standard
        }
    }
}

/// 绘制无边框柔和色块卡片（Soft Tonal Elevation，同心圆角 `14px`）。
pub(super) fn draw_soft_card(canvas: &Canvas, bounds: D2D_RECT_F, palette: &Palette) -> Result<()> {
    canvas.solid_round_rect(rounded(bounds, CARD_RADIUS), palette.surface_1)
}

/// 绘制无边框扁平列表行（默认透明，悬停或选中时显示浅色背景，禁止卡片套卡片）。
pub(super) fn draw_list_row(
    canvas: &Canvas,
    bounds: D2D_RECT_F,
    active: bool,
    hovered: bool,
    palette: &Palette,
) -> Result<()> {
    let fill = if active {
        palette.accent_soft
    } else if hovered {
        palette.surface_1
    } else {
        return Ok(());
    };
    canvas.solid_round_rect(rounded(bounds, ROW_RADIUS), fill)
}

/// 顶部分段切换胶囊（`.seg-group`），支持弹性滑动高亮指示条。
pub(super) struct SegmentedControl<'a> {
    pub bounds: D2D_RECT_F,
    pub items: Vec<(&'a str, D2D_RECT_F)>,
}

impl<'a> SegmentedControl<'a> {
    pub const HEIGHT: f32 = 24.0;
    const PAD: f32 = 3.0;
    const GAP: f32 = 2.0;

    /// 从左上角起点按选项文本宽度构造紧凑分段胶囊。
    pub fn new(left: f32, top: f32, labels: &[&'a str]) -> Self {
        let mut x = left + Self::PAD;
        let mut items = Vec::with_capacity(labels.len());
        for (i, &label) in labels.iter().enumerate() {
            if i > 0 {
                x += Self::GAP;
            }
            let width = estimate_seg_width(label);
            let item_rect = rect(x, top + Self::PAD, x + width, top + Self::HEIGHT - Self::PAD);
            items.push((label, item_rect));
            x += width;
        }
        let right = (x + Self::PAD).max(left + Self::PAD * 2.0);
        Self {
            bounds: rect(left, top, right, top + Self::HEIGHT),
            items,
        }
    }

    /// 命中测试，返回被点击的选项索引。
    pub fn hit(&self, x: f32, y: f32) -> Option<usize> {
        self.items
            .iter()
            .enumerate()
            .find_map(|(index, &(_, b))| contains(b, x, y).then_some(index))
    }

    /// 绘制分段胶囊底槽、弹性滑动高亮指示条与选项文字。
    /// `indicator_pos` 为连续索引位置（如由弹簧插值得到的 `0.0..=(len-1)`）。
    pub fn draw(
        &self,
        canvas: &Canvas,
        active_index: usize,
        indicator_pos: f32,
        hovered_index: Option<usize>,
        palette: &Palette,
    ) -> Result<()> {
        if self.items.is_empty() {
            return Ok(());
        }
        let outer_r = (self.bounds.bottom - self.bounds.top) * 0.5;
        canvas.solid_round_rect(rounded(self.bounds, outer_r), palette.surface_1)?;

        // 计算平滑插值后的高亮指示条几何区域
        let max_idx = (self.items.len() - 1) as f32;
        let pos = indicator_pos.clamp(0.0, max_idx);
        let lo = pos.floor() as usize;
        let hi = pos.ceil() as usize;
        let frac = pos - lo as f32;
        let r_lo = self.items[lo].1;
        let r_hi = self.items[hi].1;
        let ind = rect(
            r_lo.left + (r_hi.left - r_lo.left) * frac,
            r_lo.top,
            r_lo.right + (r_hi.right - r_lo.right) * frac,
            r_lo.bottom,
        );
        let shadow_sigma = 4.0 - palette.light_t;
        draw_pill_indicator(
            canvas,
            ind,
            palette.seg_pill_bg,
            palette.seg_pill_shadow,
            shadow_sigma,
            palette.seg_pill_highlight,
        )?;

        for (index, &(label, b)) in self.items.iter().enumerate() {
            let active = index == active_index;
            let hovered = hovered_index == Some(index);
            let ink = if active || hovered {
                palette.ink
            } else {
                palette.ink80
            };
            if active {
                canvas.label(label, b, 11.0, ink)?;
            } else {
                canvas.label_regular(label, b, 11.0, ink)?;
            }
        }
        Ok(())
    }
}

fn estimate_seg_width(label: &str) -> f32 {
    let mut w = 22.0; // 左右 11px 内边距
    for ch in label.chars() {
        w += if ch.is_ascii() { 6.6 } else { 11.2 };
    }
    w
}

/// 绘制带 CSS 风格柔和外投影（排除半透明胶囊本体）与 1 DIP 顶部内高光的胶囊指示条。
pub(super) fn draw_pill_indicator(
    canvas: &Canvas,
    pill: D2D_RECT_F,
    fill: D2D1_COLOR_F,
    shadow: D2D1_COLOR_F,
    shadow_sigma: f32,
    top_highlight: D2D1_COLOR_F,
) -> Result<()> {
    let radius = (pill.bottom - pill.top) * 0.5;
    let shape = rounded(pill, radius);
    let bounds = |spread: f32, dy: f32| {
        rect(
            pill.left - spread,
            pill.top + dy - spread,
            pill.right + spread,
            pill.bottom + dy + spread,
        )
    };
    // 用正态分布的等分位轮廓近似 CSS 外模糊阴影，排除半透明胶囊本身避免叠色发灰。
    canvas.with_excluded_round_rect(bounds(shadow_sigma * 2.6, 2.0), shape, || {
        let color = with_alpha(shadow, shadow.a / 16.0);
        let spreads = [
            -0.402, -0.237, -0.078, 0.078, 0.237, 0.402, 0.579, 0.776, 1.010, 1.318, 1.863,
        ];
        canvas.solid_round_rects(
            spreads.map(|z| {
                let d = z * shadow_sigma - 0.6;
                rounded(bounds(d, 2.0), (radius + d).max(0.0))
            }),
            color,
        )
    })?;
    canvas.solid_round_rect(shape, fill)?;
    // 顶部 1 DIP 内高光（inset 0 1px 0）：仅在原胶囊与下移 1 DIP 后的差集上绘制。
    canvas.with_excluded_round_rect(pill, rounded(bounds(0.0, 1.0), radius), || {
        canvas.solid_round_rect(shape, top_highlight)
    })
}

/// 缓出三次曲线（近似 `cubic-bezier(0.22, 1, 0.36, 1)`）。
pub(super) fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// 激活图标缩放回弹曲线（`0.82 -> 1.14 -> 1.0`）。
pub(super) fn dock_bounce_scale(progress: f32) -> f32 {
    let t = progress.clamp(0.0, 1.0);
    if t <= 0.0 || t >= 1.0 {
        return 1.0;
    }
    if t < 0.55 {
        let p = ease_out_cubic(t / 0.55);
        0.82 + (1.14 - 0.82) * p
    } else {
        let p = ease_out_cubic((t - 0.55) / 0.45);
        1.14 + (1.0 - 1.14) * p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_tier_matches_spec_breakpoints() {
        // 标准预设 520×280（带底栏）-> content_h = 210
        assert_eq!(LayoutTier::from_dimensions(520.0, 280.0, true), LayoutTier::Standard);
        // 大预设 680×344（带底栏）-> content_h = 274
        assert_eq!(LayoutTier::from_dimensions(680.0, 344.0, true), LayoutTier::Large);
        // 特大预设 820×400（带底栏）-> content_h = 330
        assert_eq!(LayoutTier::from_dimensions(820.0, 400.0, true), LayoutTier::ExtraLarge);
        // 边界值校验：宽够但高不够则降档
        assert_eq!(LayoutTier::from_dimensions(800.0, 370.0, true), LayoutTier::Large);
        assert_eq!(LayoutTier::from_dimensions(780.0, 380.0, true), LayoutTier::ExtraLarge);
        assert_eq!(LayoutTier::from_dimensions(640.0, 315.0, true), LayoutTier::Large);
        assert_eq!(LayoutTier::from_dimensions(639.0, 315.0, true), LayoutTier::Standard);
        // 无底栏时内容区高增加 42px
        assert_eq!(LayoutTier::from_dimensions(780.0, 338.0, false), LayoutTier::ExtraLarge);
        assert_eq!(LayoutTier::from_dimensions(640.0, 273.0, false), LayoutTier::Large);
    }

    #[test]
    fn segmented_control_hits_each_option() {
        let seg = SegmentedControl::new(14.0, 14.0, &["24小时", "未来5天"]);
        assert_eq!(seg.items.len(), 2);
        for (idx, &(_, b)) in seg.items.iter().enumerate() {
            let cx = (b.left + b.right) * 0.5;
            let cy = (b.top + b.bottom) * 0.5;
            assert_eq!(seg.hit(cx, cy), Some(idx));
        }
    }
}
