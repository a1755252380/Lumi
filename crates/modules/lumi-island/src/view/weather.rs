use lumi_core::event::{WeatherDailySlot, WeatherForecastSlot, WeatherSnapshot};
use lumi_weather::{
    WmoKind, aqi_label, format_temp, humidity_desc, sun_progress, uv_meta, wind_beaufort_level,
    wind_direction_zh, wind_level_zh, wmo_code_kind, wmo_code_to_zh,
};

use super::*;

// 单一气象主强调色（晴空蓝），明暗主题分别校准对比度。
const SKY_DARK: D2D1_COLOR_F = rgb(0x38, 0xbd, 0xf8);
const SKY_LIGHT: D2D1_COLOR_F = rgb(0x02, 0x84, 0xc7);
const SKY_SOFT_DARK: D2D1_COLOR_F = rgb(0x7d, 0xd3, 0xfc);
const SKY_SOFT_LIGHT: D2D1_COLOR_F = rgb(0x38, 0xbd, 0xf8);
const AMBER: D2D1_COLOR_F = rgb(0xf5, 0x9e, 0x0b);
const EMERALD: D2D1_COLOR_F = rgb(0x34, 0xd3, 0x99);
const ROSE: D2D1_COLOR_F = rgb(0xfb, 0x71, 0x85);

fn accent(light: bool) -> D2D1_COLOR_F {
    if light { SKY_LIGHT } else { SKY_DARK }
}

fn accent_soft(light: bool) -> D2D1_COLOR_F {
    if light { SKY_SOFT_LIGHT } else { SKY_SOFT_DARK }
}

struct WeatherLayout {
    tier: LayoutTier,
    header: D2D_RECT_F,
    refresh_btn: D2D_RECT_F,
    viewport: D2D_RECT_F,
    forecast_card: D2D_RECT_F,
    daily_card: D2D_RECT_F,
    tab_hourly: D2D_RECT_F,
    tab_daily: D2D_RECT_F,
    forecast_subtitle: D2D_RECT_F,
    curve_area: D2D_RECT_F,
    hourly_nodes: Vec<D2D_RECT_F>,
    daily_area: D2D_RECT_F,
    metrics: [D2D_RECT_F; 4],
    pager_bar: D2D_RECT_F,
    pager_dots: [D2D_RECT_F; 2],
    compact: bool,
}

impl WeatherLayout {
    fn compute(area: D2D_RECT_F, hourly_count: usize, tier: LayoutTier) -> Self {
        let w = (area.right - area.left).max(120.0);
        let h = (area.bottom - area.top).max(120.0);
        let compact = tier == LayoutTier::Standard || h < 210.0;

        let gap = if compact { 6.0 } else { 8.0 };
        let pager_gap = 4.0;
        let header_h = if compact { 33.0 } else { 31.0 };
        let pager_h = if tier == LayoutTier::Standard { 12.0 } else { 0.0 };

        let header = rect(area.left + 4.0, area.top, area.right - 4.0, area.top + header_h);
        let pager_bar = rect(area.left, area.bottom - pager_h, area.right, area.bottom);
        let viewport_bottom = if tier == LayoutTier::Standard {
            (pager_bar.top - pager_gap).max(header.bottom + gap + 64.0)
        } else {
            area.bottom
        };
        let viewport = rect(area.left, header.bottom + gap, area.right, viewport_bottom);

        let refresh_w = 56.0;
        let refresh_h = if compact { 16.0 } else { 18.0 };
        let refresh_btn = rect(
            header.right - refresh_w,
            header.bottom - refresh_h,
            header.right,
            header.bottom,
        );

        let f_pad_x = if compact { 10.0 } else { 12.0 };
        let f_pad_y = if compact { 7.0 } else { 10.0 };
        let col_gap = 10.0;

        let (forecast_card, daily_card, metrics) = match tier {
            LayoutTier::Standard => {
                let m_gap = 6.0;
                let m_w = (w - m_gap) * 0.5;
                let m_h = ((viewport.bottom - viewport.top) - m_gap).max(40.0) * 0.5;
                let metrics = [
                    rect(viewport.left, viewport.top, viewport.left + m_w, viewport.top + m_h),
                    rect(viewport.left + m_w + m_gap, viewport.top, viewport.right, viewport.top + m_h),
                    rect(viewport.left, viewport.top + m_h + m_gap, viewport.left + m_w, viewport.bottom),
                    rect(viewport.left + m_w + m_gap, viewport.top + m_h + m_gap, viewport.right, viewport.bottom),
                ];
                (viewport, viewport, metrics)
            }
            LayoutTier::Large => {
                // 大档：左 7/12 预报卡 + 右 5/12 2×2 四项指标
                let left_w = (w + col_gap) * (7.0 / 12.0) - col_gap;
                let fc = rect(viewport.left, viewport.top, viewport.left + left_w, viewport.bottom);
                let mr = rect(fc.right + col_gap, viewport.top, viewport.right, viewport.bottom);
                let m_gap = 8.0;
                let mw = (mr.right - mr.left - m_gap) * 0.5;
                let mh = (mr.bottom - mr.top - m_gap) * 0.5;
                let metrics = [
                    rect(mr.left, mr.top, mr.left + mw, mr.top + mh),
                    rect(mr.left + mw + m_gap, mr.top, mr.right, mr.top + mh),
                    rect(mr.left, mr.top + mh + m_gap, mr.left + mw, mr.bottom),
                    rect(mr.left + mw + m_gap, mr.top + mh + m_gap, mr.right, mr.bottom),
                ];
                (fc, fc, metrics)
            }
            LayoutTier::ExtraLarge => {
                // 特大档：彻底去 Tab，左上 24h 折线 + 左下 4 项指标横排 + 右侧完整 5 天温差条
                let left_w = (w - col_gap) * (7.0 / 12.0);
                let left_area = rect(viewport.left, viewport.top, viewport.left + left_w, viewport.bottom);
                let dc = rect(left_area.right + col_gap, viewport.top, viewport.right, viewport.bottom);
                let row_gap = 10.0;
                let m_h = 74.0;
                let fc = rect(left_area.left, left_area.top, left_area.right, left_area.bottom - m_h - row_gap);
                let m_top = fc.bottom + row_gap;
                let m_gap = 8.0;
                let mw = (left_area.right - left_area.left - m_gap * 3.0) * 0.25;
                let metrics = std::array::from_fn(|i| {
                    let x = left_area.left + i as f32 * (mw + m_gap);
                    rect(x, m_top, x + mw, left_area.bottom)
                });
                (fc, dc, metrics)
            }
        };

        let seg = primitives::SegmentedControl::new(
            forecast_card.left + f_pad_x,
            forecast_card.top + f_pad_y,
            &["24小时", "未来5天"],
        );
        let tab_hourly = seg.items[0].1;
        let tab_daily = seg.items[1].1;
        let forecast_subtitle = rect(
            seg.bounds.right + 8.0,
            seg.bounds.top,
            forecast_card.right - f_pad_x,
            seg.bounds.bottom,
        );

        let body_top = if tier == LayoutTier::ExtraLarge {
            forecast_card.top + f_pad_y + 20.0
        } else {
            seg.bounds.bottom + if compact { 4.0 } else { 8.0 }
        };
        let body_bottom = forecast_card.bottom - f_pad_y;
        let body_h = (body_bottom - body_top).max(32.0);
        // 严格为底部时间/图标/温度留足高度，彻底修复 24 小时底部温度被裁切的问题。
        let min_nodes_h = if compact { 48.0 } else { 54.0 };
        let curve_h = (body_h - min_nodes_h - 4.0).clamp(22.0, (body_h * 0.42).max(22.0));
        let curve_area = rect(
            forecast_card.left + f_pad_x,
            body_top,
            forecast_card.right - f_pad_x,
            body_top + curve_h,
        );
        let nodes_top = if !compact {
            (body_bottom - min_nodes_h).max(curve_area.bottom + 3.0)
        } else {
            curve_area.bottom + 3.0
        };
        let n = hourly_count.clamp(1, 7);
        let col_w = (curve_area.right - curve_area.left) / n as f32;
        let hourly_nodes = (0..n)
            .map(|i| {
                let x = curve_area.left + i as f32 * col_w;
                rect(x, nodes_top, x + col_w, body_bottom)
            })
            .collect();

        let daily_top = if tier == LayoutTier::ExtraLarge {
            daily_card.top + f_pad_y + 22.0
        } else {
            body_top
        };
        let daily_area = rect(
            daily_card.left + f_pad_x,
            daily_top,
            daily_card.right - f_pad_x,
            daily_card.bottom - f_pad_y,
        );

        let cx = (pager_bar.left + pager_bar.right) * 0.5;
        let dot_hit_w = 28.0;
        let pager_dots = [
            rect(cx - dot_hit_w, pager_bar.top - 2.0, cx, pager_bar.bottom + 2.0),
            rect(cx, pager_bar.top - 2.0, cx + dot_hit_w, pager_bar.bottom + 2.0),
        ];

        Self {
            tier,
            header,
            refresh_btn,
            viewport,
            forecast_card,
            daily_card,
            tab_hourly,
            tab_daily,
            forecast_subtitle,
            curve_area,
            hourly_nodes,
            daily_area,
            metrics,
            pager_bar,
            pager_dots,
            compact,
        }
    }
}

pub(super) fn hit_test(
    state: &IslandState,
    area: D2D_RECT_F,
    tier: LayoutTier,
    x: f32,
    y: f32,
) -> Option<IslandHit> {
    if !state.weather_enabled || !contains(area, x, y) {
        return None;
    }
    let Some(weather) = state.weather.as_ref() else {
        return Some(IslandHit::RefreshWeather);
    };
    if weather.error.is_some() && weather.slots.is_empty() {
        return Some(IslandHit::RefreshWeather);
    }

    let layout = WeatherLayout::compute(area, weather.slots.len().max(1), tier);

    if tier == LayoutTier::Standard {
        for (page, dot_rect) in layout.pager_dots.iter().enumerate() {
            if contains(*dot_rect, x, y) {
                return Some(IslandHit::WeatherPage(page));
            }
        }
    }

    if contains(layout.refresh_btn, x, y)
        || (contains(layout.header, x, y) && x >= layout.header.right - 90.0)
    {
        return Some(IslandHit::RefreshWeather);
    }

    let show_forecast = tier != LayoutTier::Standard || state.weather_page() == 0;
    if show_forecast {
        if tier != LayoutTier::ExtraLarge {
            if contains(layout.tab_hourly, x, y) {
                return Some(IslandHit::WeatherTab(false));
            }
            if contains(layout.tab_daily, x, y) {
                return Some(IslandHit::WeatherTab(true));
            }
        }
        if tier == LayoutTier::ExtraLarge || !state.weather_daily_tab {
            for (idx, node) in layout.hourly_nodes.iter().enumerate() {
                if contains(*node, x, y) {
                    return Some(IslandHit::WeatherHourlyNode(idx));
                }
            }
        }
    }

    None
}

pub(super) fn draw(
    canvas: &Canvas,
    state: &IslandState,
    area: D2D_RECT_F,
    tier: LayoutTier,
    palette: &Palette,
) -> Result<()> {
    let Some(weather) = state.weather.as_ref().filter(|_| state.weather_enabled) else {
        primitives::draw_soft_card(canvas, area, palette)?;
        let label = if state.weather_enabled {
            "正在获取实时天气…"
        } else {
            "天气监控已关闭（可在设置中心开启）"
        };
        return canvas.label(label, area, 12.0, palette.status_text);
    };
    if let Some(error) = weather
        .error
        .as_deref()
        .filter(|_| weather.slots.is_empty())
    {
        primitives::draw_soft_card(canvas, area, palette)?;
        return canvas.label(error, area, 12.0, palette.status_text);
    }

    let layout = WeatherLayout::compute(area, weather.slots.len().max(1), tier);
    draw_header(canvas, state, weather, &layout, palette)?;

    let drag_dx = state.local_drag_dx();
    match tier {
        LayoutTier::Standard => {
            let offset = state.weather_page_offset();
            let slide_w = (layout.viewport.right - layout.viewport.left) + 16.0;
            let clip = rect(
                layout.viewport.left - 1.0,
                layout.viewport.top - 1.0,
                layout.viewport.right + 1.0,
                layout.viewport.bottom + 1.0,
            );
            canvas.with_clip(clip, || {
                if offset < 0.999 {
                    canvas.with_translation(-offset * slide_w + drag_dx, 0.0, || {
                        draw_forecast_card(canvas, state, weather, &layout, palette)
                    })?;
                }
                if offset > 0.001 {
                    canvas.with_translation((1.0 - offset) * slide_w + drag_dx, 0.0, || {
                        draw_metrics(canvas, state, weather, &layout, palette)
                    })?;
                }
                Ok(())
            })?;
            draw_pager(canvas, state, &layout, palette, offset)?;
        }
        LayoutTier::Large => {
            draw_forecast_card(canvas, state, weather, &layout, palette)?;
            draw_metrics(canvas, state, weather, &layout, palette)?;
        }
        LayoutTier::ExtraLarge => {
            // 特大档：彻底去 Tab，左上 24h + 左下 4 项指标横排 + 右侧完整 5 天
            primitives::draw_soft_card(canvas, layout.forecast_card, palette)?;
            canvas.label_left(
                "24小时温度趋势",
                rect(
                    layout.forecast_card.left + 12.0,
                    layout.forecast_card.top + 8.0,
                    layout.forecast_card.right - 12.0,
                    layout.forecast_card.top + 24.0,
                ),
                11.0,
                palette.ink80,
            )?;
            let hovered = match state.hovered_hit {
                Some(IslandHit::WeatherHourlyNode(idx)) => Some(idx),
                _ => None,
            };
            draw_hourly_view(canvas, state, &weather.slots, &layout, palette, hovered)?;
            draw_metrics(canvas, state, weather, &layout, palette)?;

            primitives::draw_soft_card(canvas, layout.daily_card, palette)?;
            let title_row = rect(
                layout.daily_card.left + 12.0,
                layout.daily_card.top + 8.0,
                layout.daily_card.right - 12.0,
                layout.daily_card.top + 24.0,
            );
            canvas.label_left("未来5天预报", title_row, 11.0, palette.ink80)?;
            if !weather.daily.is_empty() {
                let count = weather.daily.len().min(5);
                let min_c = weather.daily[..count].iter().map(|d| d.min_c).fold(f32::INFINITY, f32::min);
                let max_c = weather.daily[..count].iter().map(|d| d.max_c).fold(f32::NEG_INFINITY, f32::max);
                canvas.label_right(
                    &format!(
                        "{}° ~ {}°",
                        format_temp(min_c, state.weather_fahrenheit),
                        format_temp(max_c, state.weather_fahrenheit)
                    ),
                    title_row,
                    10.0,
                    palette.muted,
                )?;
            }
            draw_daily_view(canvas, state, weather, &weather.daily, &layout, palette)?;
        }
    }

    Ok(())
}

fn card_fill(light: bool) -> D2D1_COLOR_F {
    if light {
        rgba(0.059, 0.090, 0.165, 0.035)
    } else {
        rgba(1.0, 1.0, 1.0, 0.045)
    }
}

fn card_border(light: bool) -> D2D1_COLOR_F {
    if light {
        rgba(0.059, 0.090, 0.165, 0.08)
    } else {
        rgba(1.0, 1.0, 1.0, 0.08)
    }
}

fn hairline(light: bool) -> D2D1_COLOR_F {
    if light {
        rgba(0.059, 0.090, 0.165, 0.06)
    } else {
        rgba(1.0, 1.0, 1.0, 0.055)
    }
}

fn draw_header(
    canvas: &Canvas,
    state: &IslandState,
    weather: &WeatherSnapshot,
    layout: &WeatherLayout,
    palette: &Palette,
) -> Result<()> {
    let h = layout.header;
    let compact = layout.compact;
    let fahr = state.weather_fahrenheit;

    // 左侧：主温度数字 + 度数符号
    let temp_str = format!("{}", format_temp(weather.temp_c, fahr));
    let temp_font = if layout.tier == LayoutTier::Large { 32.0 } else if compact { 30.0 } else { 36.0 };
    let temp_w = canvas.label_width_semibold(&temp_str, temp_font)?.max(28.0);
    canvas.label_left(
        &temp_str,
        rect(h.left, h.top, h.left + temp_w + 4.0, h.bottom),
        temp_font,
        palette.ink,
    )?;
    let deg_x = h.left + temp_w + 1.0;
    canvas.label_left_regular(
        "°",
        rect(
            deg_x,
            h.top + if compact { 2.0 } else { 3.0 },
            deg_x + 12.0,
            h.top + if compact { 18.0 } else { 22.0 },
        ),
        if compact { 14.0 } else { 18.0 },
        palette.ink80,
    )?;

    // 主天气矢量图标
    let icon_size = if layout.tier == LayoutTier::Large { 22.0 } else if compact { 28.0 } else { 34.0 };
    let icon_x = deg_x + 12.0;
    let icon_y = (h.top + h.bottom - icon_size) * 0.5;
    draw_weather_icon(
        canvas,
        weather.code,
        !weather.is_night,
        icon_x,
        icon_y,
        icon_size,
    )?;

    // 中左：天气状况 · 体感温度 + 最高 / 最低温
    let info_x = icon_x + icon_size + 10.0;
    let info_right = (h.right - 144.0).max(info_x + 80.0);
    let mid_y = (h.top + h.bottom) * 0.5;
    let feels = format_temp(weather.feels_like_c, fahr);
    let desc_line = format!("{} · 体感 {}°", weather.condition, feels);
    canvas.label_left(
        &desc_line,
        rect(info_x, h.top + 2.0, info_right, mid_y + 1.0),
        if compact { 12.0 } else { 13.0 },
        palette.ink,
    )?;

    let (today_high, today_low) = weather
        .daily
        .first()
        .map(|d| (format_temp(d.max_c, fahr), format_temp(d.min_c, fahr)))
        .unwrap_or_else(|| {
            let cur = format_temp(weather.temp_c, fahr);
            (cur, cur)
        });
    let hl_line = format!("最高 {today_high}°  最低 {today_low}°");
    canvas.label_left_regular(
        &hl_line,
        rect(info_x, mid_y + 1.0, info_right, h.bottom - 1.0),
        if compact { 10.5 } else { 11.0 },
        palette.muted,
    )?;

    // 右侧顶部：克制中性定位针 + 城市名
    let city_font = if compact { 12.0 } else { 13.0 };
    let city_w = canvas
        .label_width_semibold(&weather.city, city_font)?
        .min(112.0);
    let city_rect = rect(h.right - city_w - 2.0, h.top + 2.0, h.right, mid_y + 1.0);
    canvas.label_right(&weather.city, city_rect, city_font, palette.ink)?;
    draw_pin_icon(
        canvas,
        city_rect.left - 13.0,
        (city_rect.top + city_rect.bottom) * 0.5 - 5.5,
        11.0,
        palette.muted,
        palette.fill,
    )?;

    // 右侧底部：AQI 静谧状态点 + 更新时间与刷新按钮（统一基线对齐）
    let refresh_hovered = state.hovered_hit == Some(IslandHit::RefreshWeather);
    let refresh_color = if refresh_hovered {
        palette.ink
    } else if weather.error.is_some() {
        palette.amber
    } else {
        palette.muted
    };
    let time_label = if weather.error.is_some() {
        "缓存"
    } else if weather.updated_at.is_empty() {
        "--:--"
    } else {
        weather.updated_at.as_str()
    };
    let rb = layout.refresh_btn;
    let meta_rect = rect(rb.left, mid_y + 1.0, rb.right - 14.0, h.bottom - 1.0);
    canvas.label_right(time_label, meta_rect, 10.0, refresh_color)?;
    draw_refresh_icon(
        canvas,
        rb.right - 10.0,
        (meta_rect.top + meta_rect.bottom) * 0.5 - 5.0,
        10.0,
        refresh_color,
    )?;

    if state.weather_show_aqi
        && let Some(aqi) = weather.aqi
    {
        let dot_color = aqi_dot_color(aqi, state.light_mode);
        let aqi_text = format!("AQI {} · {}", aqi, aqi_label(aqi));
        let text_w = canvas.label_width(&aqi_text, 10.0)?;
        let aqi_right = rb.left - 10.0;
        let aqi_left = aqi_right - text_w;
        canvas.label_right(
            &aqi_text,
            rect(aqi_left - 2.0, meta_rect.top, aqi_right, meta_rect.bottom),
            10.0,
            palette.ink80,
        )?;
        canvas.fill_circle(
            D2D_POINT_2F {
                x: aqi_left - 7.0,
                y: (meta_rect.top + meta_rect.bottom) * 0.5,
            },
            2.5,
            dot_color,
        )?;
    }

    Ok(())
}

fn draw_forecast_card(
    canvas: &Canvas,
    state: &IslandState,
    weather: &WeatherSnapshot,
    layout: &WeatherLayout,
    palette: &Palette,
) -> Result<()> {
    let card = layout.forecast_card;
    primitives::draw_soft_card(canvas, card, palette)?;

    let f_pad_x = if layout.compact { 10.0 } else { 12.0 };
    let f_pad_y = if layout.compact { 7.0 } else { 10.0 };
    let daily_label = match weather.daily.len() {
        1 => "未来1天",
        2 => "未来2天",
        3 => "未来3天",
        4 => "未来4天",
        _ => "未来5天",
    };
    let seg = primitives::SegmentedControl::new(
        card.left + f_pad_x,
        card.top + f_pad_y,
        &["24小时", daily_label],
    );
    let active_idx = usize::from(state.weather_daily_tab);
    let hovered_seg = match state.hovered_hit {
        Some(IslandHit::WeatherTab(false)) => Some(0),
        Some(IslandHit::WeatherTab(true)) => Some(1),
        _ => None,
    };
    let indicator = if (state.weather_seg_pos() - active_idx as f32).abs() > 1.0 {
        active_idx as f32
    } else {
        state.weather_seg_pos()
    };
    seg.draw(canvas, active_idx, indicator, hovered_seg, palette)?;

    let hovered_node = match state.hovered_hit {
        Some(IslandHit::WeatherHourlyNode(idx)) if !state.weather_daily_tab => {
            weather.slots.get(idx).map(|slot| (idx, slot))
        }
        _ => None,
    };
    if let Some((_, slot)) = hovered_node {
        let t = format_temp(slot.temp_c, state.weather_fahrenheit);
        let desc = wmo_code_to_zh(slot.code as i32);
        let subtitle = if slot.precip_prob > 0 {
            format!("{} · {} {}° · 降水 {}%", slot.hour, desc, t, slot.precip_prob)
        } else {
            format!("{} · {} {}°", slot.hour, desc, t)
        };
        canvas.label_right(
            &subtitle,
            layout.forecast_subtitle,
            if layout.compact { 9.5 } else { 10.5 },
            accent(state.light_mode),
        )?;
    } else if state.weather_daily_tab && !weather.daily.is_empty() {
        let count = weather.daily.len().min(5);
        let min_c = weather.daily[..count]
            .iter()
            .map(|d| d.min_c)
            .fold(f32::INFINITY, f32::min);
        let max_c = weather.daily[..count]
            .iter()
            .map(|d| d.max_c)
            .fold(f32::NEG_INFINITY, f32::max);
        let range_text = format!(
            "{}日温差 {}° ~ {}°",
            count,
            format_temp(min_c, state.weather_fahrenheit),
            format_temp(max_c, state.weather_fahrenheit),
        );
        canvas.label_right(
            &range_text,
            layout.forecast_subtitle,
            if layout.compact { 9.5 } else { 10.0 },
            palette.muted,
        )?;
    }

    let inner_dx = if layout.tier == LayoutTier::Large {
        state.local_drag_dx()
    } else {
        0.0
    };
    let body_clip = rect(card.left + 2.0, seg.bounds.bottom, card.right - 2.0, card.bottom - 2.0);
    canvas.with_clip(body_clip, || {
        canvas.with_translation(inner_dx, 0.0, || {
            if state.weather_daily_tab {
                draw_daily_view(canvas, state, weather, &weather.daily, layout, palette)
            } else {
                draw_hourly_view(
                    canvas,
                    state,
                    &weather.slots,
                    layout,
                    palette,
                    hovered_node.map(|(i, _)| i),
                )
            }
        })
    })
}

fn draw_hourly_view(
    canvas: &Canvas,
    state: &IslandState,
    slots: &[WeatherForecastSlot],
    layout: &WeatherLayout,
    palette: &Palette,
    hovered_idx: Option<usize>,
) -> Result<()> {
    if slots.is_empty() {
        return canvas.label("暂无逐小时预报", layout.daily_area, 11.0, palette.muted);
    }

    let count = slots.len().min(7);
    let min_t = slots[..count]
        .iter()
        .map(|s| s.temp_c)
        .fold(f32::INFINITY, f32::min);
    let max_t = slots[..count]
        .iter()
        .map(|s| s.temp_c)
        .fold(f32::NEG_INFINITY, f32::max);
    let span = (max_t - min_t).max(1.0);

    let curve = layout.curve_area;
    let pad_top = 6.0;
    let pad_bot = 6.0;
    let usable_h = (curve.bottom - curve.top - pad_top - pad_bot).max(8.0);

    let points: Vec<(f32, f32)> = slots[..count]
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let node = layout.hourly_nodes.get(i).copied().unwrap_or(curve);
            let x = (node.left + node.right) * 0.5;
            let norm = ((s.temp_c - min_t) / span).clamp(0.0, 1.0);
            let y = curve.top + pad_top + (1.0 - norm) * usable_h;
            (x, y)
        })
        .collect();

    let sky = accent(state.light_mode);
    let sky_soft = accent_soft(state.light_mode);

    // 底部极细基线，托住温度曲线。
    canvas.stroke_line(
        D2D_POINT_2F { x: curve.left, y: curve.bottom },
        D2D_POINT_2F { x: curve.right, y: curve.bottom },
        1.0,
        card_border(state.light_mode),
    )?;

    // 单色系柔和面积填充 + 同色系平滑温度曲线（全场唯一主视觉）。
    canvas.fill_bezier_area(
        &points,
        curve.bottom,
        with_alpha(sky, if state.light_mode { 0.14 } else { 0.18 }),
        with_alpha(sky, 0.0),
    )?;
    let line_stops = [
        D2D1_GRADIENT_STOP { position: 0.0, color: sky_soft },
        D2D1_GRADIENT_STOP { position: 1.0, color: sky },
    ];
    canvas.stroke_linear_bezier(&points, 2.2, &line_stops)?;

    // 标志性细节：当下/悬停节点向下投射极细垂直对齐锚线。
    let active_idx = hovered_idx.unwrap_or(0);
    if let Some(&(ax, ay)) = points.get(active_idx) {
        canvas.stroke_line(
            D2D_POINT_2F { x: ax, y: ay + 4.0 },
            D2D_POINT_2F { x: ax, y: curve.bottom },
            1.0,
            with_alpha(sky, 0.36),
        )?;
    }

    // 曲线节点圆点：仅活跃节点用白芯强调环，其余克制收敛。
    for (i, &(x, y)) in points.iter().enumerate() {
        let is_active = i == active_idx;
        let r = if is_active { 3.8 } else { 2.2 };
        if is_active {
            canvas.fill_circle(D2D_POINT_2F { x, y }, r, rgb(0xff, 0xff, 0xff))?;
            canvas.stroke_circle(D2D_POINT_2F { x, y }, r, 1.6, sky)?;
        } else {
            canvas.fill_circle(D2D_POINT_2F { x, y }, r, sky)?;
        }
    }

    // 底部 7 个节点列（空间充裕，时间/图标/温度/降水概率层次分明）
    let compact = layout.compact;
    let fahr = state.weather_fahrenheit;
    for (i, slot) in slots[..count].iter().enumerate() {
        let Some(&node) = layout.hourly_nodes.get(i) else {
            continue;
        };
        if hovered_idx == Some(i) {
            let hover_bg = if state.light_mode {
                rgba(0.059, 0.090, 0.165, 0.05)
            } else {
                rgba(1.0, 1.0, 1.0, 0.06)
            };
            canvas.solid_round_rect(rounded(node, 8.0), hover_bg)?;
        }

        let nh = (node.bottom - node.top).max(36.0);
        let time_h = (nh * 0.24).clamp(11.0, 14.0);
        let time_color = if i == active_idx { sky } else { palette.muted };
        canvas.label(
            &slot.hour,
            rect(node.left, node.top, node.right, node.top + time_h),
            if compact { 9.5 } else { 10.0 },
            time_color,
        )?;

        let temp_h = if compact { 14.0 } else { 16.0 };
        let avail_for_icon = (nh - time_h - temp_h - 4.0).max(12.0);
        let icon_s = avail_for_icon.min(if compact { 16.0 } else { 19.0 });
        let icon_x = (node.left + node.right - icon_s) * 0.5;
        let icon_y = node.top + time_h + 2.0;
        draw_weather_icon(canvas, slot.code, !slot.is_night, icon_x, icon_y, icon_s)?;

        let temp_top = (icon_y + icon_s + 2.0).min(node.bottom - temp_h);
        let temp_str = format!("{}°", format_temp(slot.temp_c, fahr));
        canvas.label(
            &temp_str,
            rect(node.left, temp_top, node.right, node.bottom),
            if compact { 10.5 } else { 11.5 },
            if i == active_idx { palette.ink } else { palette.ink80 },
        )?;
    }
    Ok(())
}

fn draw_daily_view(
    canvas: &Canvas,
    state: &IslandState,
    weather: &WeatherSnapshot,
    daily: &[WeatherDailySlot],
    layout: &WeatherLayout,
    palette: &Palette,
) -> Result<()> {
    if daily.is_empty() {
        return canvas.label("暂无多日预报", layout.daily_area, 11.0, palette.muted);
    }

    let count = daily.len().min(5);
    let global_min = daily[..count]
        .iter()
        .map(|d| d.min_c)
        .fold(f32::INFINITY, f32::min);
    let global_max = daily[..count]
        .iter()
        .map(|d| d.max_c)
        .fold(f32::NEG_INFINITY, f32::max);
    let span = (global_max - global_min).max(1.0);

    let area = layout.daily_area;
    let row_h = (area.bottom - area.top) / count as f32;
    let compact = layout.compact;
    let fahr = state.weather_fahrenheit;
    let sky = accent(state.light_mode);
    let sky_soft = accent_soft(state.light_mode);

    let track_bg = if state.light_mode {
        rgba(0.059, 0.090, 0.165, 0.08)
    } else {
        rgba(1.0, 1.0, 1.0, 0.09)
    };
    let div_color = hairline(state.light_mode);

    for (idx, day) in daily[..count].iter().enumerate() {
        let top = area.top + idx as f32 * row_h;
        let bottom = top + row_h;
        let cy = (top + bottom) * 0.5;

        // 行间极细分割线，避免列表粘连。
        if idx > 0 {
            canvas.stroke_line(
                D2D_POINT_2F { x: area.left, y: top },
                D2D_POINT_2F { x: area.right, y: top },
                1.0,
                div_color,
            )?;
        }

        // 列宽分配：[星期 40] [图标 26] [降水 34] [低温 30] [温差条 flex] [高温 30]
        let x0 = area.left;
        let x1 = x0 + 40.0;
        let x2 = x1 + 26.0;
        let x3 = x2 + 34.0;
        let x4 = x3 + 30.0;
        let x5 = (area.right - 30.0).max(x4 + 44.0);

        let font_size = if compact { 10.5 } else { 11.5 };
        let day_color = if idx == 0 { palette.ink } else { palette.ink80 };
        canvas.label_left(&day.day, rect(x0, top, x1, bottom), font_size, day_color)?;

        let icon_s = if compact { 15.0 } else { 18.0 };
        draw_weather_icon(
            canvas,
            day.code,
            true,
            x1 + (x2 - x1 - icon_s) * 0.5,
            cy - icon_s * 0.5,
            icon_s,
        )?;

        if day.precip_prob > 0 {
            canvas.label_left_regular(
                &format!("{}%", day.precip_prob),
                rect(x2 + 2.0, top, x3, bottom),
                if compact { 9.5 } else { 10.0 },
                sky,
            )?;
        }

        let min_str = format!("{}°", format_temp(day.min_c, fahr));
        canvas.label_right(
            &min_str,
            rect(x3, top, x4 - 6.0, bottom),
            font_size,
            palette.muted,
        )?;

        let bar_h = if compact { 4.0 } else { 5.0 };
        let bar_track = rect(x4 + 4.0, cy - bar_h * 0.5, x5 - 4.0, cy + bar_h * 0.5);
        canvas.solid_round_rect(rounded(bar_track, bar_h * 0.5), track_bg)?;

        let track_w = (bar_track.right - bar_track.left).max(1.0);
        let left_frac = ((day.min_c - global_min) / span).clamp(0.0, 1.0);
        let width_frac = ((day.max_c - day.min_c) / span).clamp(0.12, 1.0 - left_frac);
        let fill_rect = rect(
            bar_track.left + track_w * left_frac,
            bar_track.top,
            bar_track.left + track_w * (left_frac + width_frac).min(1.0),
            bar_track.bottom,
        );
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: sky_soft },
            D2D1_GRADIENT_STOP { position: 1.0, color: sky },
        ];
        canvas.linear_round_rect(
            rounded(fill_rect, bar_h * 0.5),
            D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F { x: fill_rect.left, y: cy },
                endPoint: D2D_POINT_2F { x: fill_rect.right, y: cy },
            },
            &stops,
        )?;

        // 今日温差条上标记当前实时温度圆点，一眼定位当下在今日温差中的位置。
        if idx == 0 {
            let cur_frac = ((weather.temp_c - global_min) / span).clamp(left_frac, (left_frac + width_frac).min(1.0));
            let dot_x = (bar_track.left + track_w * cur_frac)
                .clamp(fill_rect.left + 2.5, (fill_rect.right - 2.5).max(fill_rect.left + 2.5));
            let dot_r = bar_h * 0.62;
            canvas.fill_circle(D2D_POINT_2F { x: dot_x, y: cy }, dot_r, rgb(0xff, 0xff, 0xff))?;
            canvas.stroke_circle(D2D_POINT_2F { x: dot_x, y: cy }, dot_r, 1.2, sky)?;
        }

        let max_str = format!("{}°", format_temp(day.max_c, fahr));
        canvas.label_right(&max_str, rect(x5, top, area.right, bottom), font_size, palette.ink)?;
    }

    Ok(())
}

fn draw_metrics(
    canvas: &Canvas,
    state: &IslandState,
    weather: &WeatherSnapshot,
    layout: &WeatherLayout,
    palette: &Palette,
) -> Result<()> {
    let compact = layout.compact;
    let large = layout.tier == LayoutTier::Large;
    let xl = layout.tier == LayoutTier::ExtraLarge;
    let pad_x = 10.0;
    let pad_y = if compact { 6.0 } else { 9.0 };
    let title_font = if compact { 10.0 } else { 10.5 };
    let val_font = 15.0;
    let desc_font = if compact { 9.5 } else { 10.5 };
    let head_h = if compact { 13.0 } else { 15.0 };
    let val_h = if compact || xl { 18.0 } else { 23.0 };
    let sky = accent(state.light_mode);
    let track_bg = if state.light_mode {
        rgba(0.059, 0.090, 0.165, 0.09)
    } else {
        rgba(1.0, 1.0, 1.0, 0.10)
    };

    for card in layout.metrics {
        primitives::draw_soft_card(canvas, card, palette)?;
    }

    // 1. 湿度（左上）：数值 + 语义状态 + 底部湿度进度条
    let value_top = |card: D2D_RECT_F| {
        if large {
            (card.top + card.bottom - val_h) * 0.5 + 4.0
        } else {
            card.top + pad_y + head_h + if compact { 2.0 } else { 4.0 }
        }
    };
    let c0 = layout.metrics[0];
    let val_top = value_top(c0);
    canvas.label_left_regular(
        "湿度",
        rect(c0.left + pad_x, c0.top + pad_y, c0.right - 26.0, c0.top + pad_y + head_h),
        title_font,
        palette.muted,
    )?;
    draw_droplet_icon(
        canvas,
        c0.right - pad_x - 11.0,
        c0.top + pad_y + 1.0,
        11.0,
        palette.muted,
    )?;
    let hum_val = format!("{}%", weather.humidity);
    let hum_w = canvas.label_width_semibold(&hum_val, val_font)?;
    canvas.label_left(
        &hum_val,
        rect(c0.left + pad_x, val_top, c0.left + pad_x + hum_w + 4.0, val_top + val_h),
        val_font,
        palette.ink,
    )?;
    if !xl {
        canvas.label_right(
            humidity_desc(weather.humidity),
            rect(c0.left + pad_x + hum_w + 6.0, val_top + 2.0, c0.right - pad_x, val_top + val_h),
            desc_font,
            palette.muted,
        )?;
    }
    let bar_h = 4.0;
    let bar_y0 = (c0.bottom - pad_y - bar_h).max(val_top + val_h + 2.0);
    if bar_y0 + bar_h <= c0.bottom - 2.0 {
        let track = rect(c0.left + pad_x, bar_y0, c0.right - pad_x, bar_y0 + bar_h);
        canvas.solid_round_rect(rounded(track, bar_h * 0.5), track_bg)?;
        let frac = (f32::from(weather.humidity) / 100.0).clamp(0.04, 1.0);
        let fill = rect(
            track.left,
            track.top,
            (track.left + (track.right - track.left) * frac).max(track.left + bar_h),
            track.bottom,
        );
        canvas.solid_round_rect(rounded(fill, bar_h * 0.5), with_alpha(sky, 0.80))?;
    }

    // 2. 风力（右上）：主数值 + 辅助换算 + 底部风向与风力描述
    let c1 = layout.metrics[1];
    let val_top1 = value_top(c1);
    canvas.label_left_regular(
        "风力",
        rect(c1.left + pad_x, c1.top + pad_y, c1.right - 26.0, c1.top + pad_y + head_h),
        title_font,
        palette.muted,
    )?;
    draw_wind_arrow(
        canvas,
        c1.right - pad_x - 5.5,
        c1.top + pad_y + 6.5,
        5.0,
        weather.wind_direction_deg,
        palette.muted,
    )?;
    let kmh_str = format!("{} km/h", weather.wind_speed_kmh.round() as i32);
    let level_str = format!("{} 级", wind_beaufort_level(weather.wind_speed_kmh));
    let (wind_main, wind_sub) = if state.weather_wind_kmh {
        (&kmh_str, &level_str)
    } else {
        (&level_str, &kmh_str)
    };
    let wind_font = if state.weather_wind_kmh && compact { 13.5 } else { val_font };
    let wind_w = canvas.label_width_semibold(wind_main, wind_font)?;
    canvas.label_left(
        wind_main,
        rect(c1.left + pad_x, val_top1, c1.left + pad_x + wind_w + 4.0, val_top1 + val_h),
        wind_font,
        palette.ink,
    )?;
    if c1.left + pad_x + wind_w + 34.0 <= c1.right - pad_x {
        canvas.label_right(
            wind_sub,
            rect(c1.left + pad_x + wind_w + 6.0, val_top1 + 2.0, c1.right - pad_x, val_top1 + val_h),
            desc_font,
            palette.muted,
        )?;
    }
    let desc_top1 = (val_top1 + val_h + 1.0).min(c1.bottom - pad_y - 12.0);
    if c1.bottom - pad_y - desc_top1 >= 8.0 {
        let dir_desc = format!(
            "{} · {}",
            wind_direction_zh(weather.wind_direction_deg),
            wind_level_zh(weather.wind_speed_kmh)
        );
        canvas.label_left_regular(
            &dir_desc,
            rect(c1.left + pad_x, desc_top1, c1.right - pad_x, c1.bottom - pad_y + 2.0),
            desc_font,
            palette.muted,
        )?;
    }

    // 3. 紫外线（左下）：数值 + 语义等级 + 建议 + 底部光谱标尺
    let c2 = layout.metrics[2];
    let val_top2 = value_top(c2);
    canvas.label_left_regular(
        "紫外线",
        rect(c2.left + pad_x, c2.top + pad_y, c2.right - 26.0, c2.top + pad_y + head_h),
        title_font,
        palette.muted,
    )?;
    draw_mini_sun_icon(
        canvas,
        c2.right - pad_x - 5.5,
        c2.top + pad_y + 6.5,
        5.0,
        palette.muted,
    )?;
    let (uv_label, uv_desc) = uv_meta(weather.uv_index);
    let uv_desc = if large && uv_label == "弱" { "无需防护" } else { uv_desc };
    let uv_str = format!("{:.1}", weather.uv_index);
    let uv_w = canvas.label_width_semibold(&uv_str, val_font)?;
    canvas.label_left(
        &uv_str,
        rect(c2.left + pad_x, val_top2, c2.left + pad_x + uv_w + 4.0, val_top2 + val_h),
        val_font,
        palette.ink,
    )?;
    let uv_fg = uv_color(weather.uv_index, state.light_mode);
    let label_x = c2.left + pad_x + uv_w + 6.0;
    let label_w = canvas.label_width_semibold(uv_label, 11.0)?;
    if label_x + label_w <= c2.right - pad_x {
        canvas.label_left(
            uv_label,
            rect(label_x, val_top2 + 2.0, label_x + label_w + 4.0, val_top2 + val_h),
            11.0,
            uv_fg,
        )?;
    }
    if !xl && label_x + label_w + 16.0 < c2.right - pad_x {
        canvas.label_right(
            uv_desc,
            rect(label_x + label_w + 6.0, val_top2 + 2.0, c2.right - pad_x, val_top2 + val_h),
            desc_font,
            palette.muted,
        )?;
    }
    let bar_y2 = (c2.bottom - pad_y - bar_h).max(val_top2 + val_h + 2.0);
    if bar_y2 + bar_h <= c2.bottom - 2.0 {
        let track = rect(c2.left + pad_x, bar_y2, c2.right - pad_x, bar_y2 + bar_h);
        let uv_stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: with_alpha(EMERALD, 0.72) },
            D2D1_GRADIENT_STOP { position: 0.5, color: with_alpha(AMBER, 0.78) },
            D2D1_GRADIENT_STOP { position: 1.0, color: with_alpha(ROSE, 0.85) },
        ];
        canvas.linear_round_rect(
            rounded(track, bar_h * 0.5),
            D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F { x: track.left, y: bar_y2 },
                endPoint: D2D_POINT_2F { x: track.right, y: bar_y2 },
            },
            &uv_stops,
        )?;
        let uv_frac = (weather.uv_index / 11.0).clamp(0.0, 1.0);
        let dot_x = (track.left + (track.right - track.left) * uv_frac)
            .clamp(track.left + 2.5, (track.right - 2.5).max(track.left + 2.5));
        let dot_y = bar_y2 + bar_h * 0.5;
        canvas.fill_circle(D2D_POINT_2F { x: dot_x, y: dot_y }, 3.0, rgb(0xff, 0xff, 0xff))?;
        canvas.stroke_circle(D2D_POINT_2F { x: dot_x, y: dot_y }, 3.0, 1.2, uv_fg)?;
    }

    // 4. 日出 / 日落（右下）：日出日落时间 + 底部琥珀色日照进度条
    let c3 = layout.metrics[3];
    let val_top3 = value_top(c3);
    canvas.label_left_regular(
        "日出 / 日落",
        rect(c3.left + pad_x, c3.top + pad_y, c3.right - 26.0, c3.top + pad_y + head_h),
        title_font,
        palette.muted,
    )?;
    draw_sunrise_icon(
        canvas,
        c3.right - pad_x - 11.0,
        c3.top + pad_y + 1.0,
        11.0,
        palette.muted,
    )?;
    let time_font = if xl { 10.5 } else if large { 12.0 } else { 13.0 };
    canvas.label_left(
        &weather.sunrise,
        rect(c3.left + pad_x, val_top3 + 1.0, c3.right - pad_x, val_top3 + val_h),
        time_font,
        palette.ink,
    )?;
    canvas.label_right(
        &weather.sunset,
        rect(c3.left + pad_x, val_top3 + 1.0, c3.right - pad_x, val_top3 + val_h),
        time_font,
        palette.ink80,
    )?;

    let sun_bar_h = 4.5;
    let bar_y3 = (c3.bottom - pad_y - sun_bar_h).max(val_top3 + val_h + 2.0);
    if bar_y3 + sun_bar_h <= c3.bottom - 2.0 {
        let track = rect(c3.left + pad_x, bar_y3, c3.right - pad_x, bar_y3 + sun_bar_h);
        canvas.solid_round_rect(rounded(track, sun_bar_h * 0.5), track_bg)?;
        let progress = sun_progress(&weather.sunrise, &weather.sunset, weather.is_night);
        let track_w = (track.right - track.left).max(sun_bar_h);
        let fill_w = (track_w * progress).max(sun_bar_h);
        let fill = rect(track.left, track.top, (track.left + fill_w).min(track.right), track.bottom);
        let sun_color = if state.light_mode {
            rgb(0xd9, 0x77, 0x06)
        } else {
            AMBER
        };
        canvas.solid_round_rect(rounded(fill, sun_bar_h * 0.5), with_alpha(sun_color, 0.78))?;
        canvas.fill_circle(
            D2D_POINT_2F {
                x: fill.right.min(track.right - 2.5).max(track.left + 2.5),
                y: bar_y3 + sun_bar_h * 0.5,
            },
            3.0,
            sun_color,
        )?;
    }

    Ok(())
}

/// 底部居中变形胶囊分页指示器（跟随 `weather_page_offset` 弹簧平滑伸缩）。
fn draw_pager(
    canvas: &Canvas,
    state: &IslandState,
    layout: &WeatherLayout,
    palette: &Palette,
    offset: f32,
) -> Result<()> {
    let bar = layout.pager_bar;
    let cx = (bar.left + bar.right) * 0.5;
    let cy = (bar.top + bar.bottom) * 0.5;
    let hovered_page = match state.hovered_hit {
        Some(IslandHit::WeatherPage(p)) => Some(p),
        _ => None,
    };

    // 悬停时浮现极克制浅底胶囊，明确提示可点击切页。
    if hovered_page.is_some() {
        let pill = rect(cx - 24.0, cy - 6.0, cx + 24.0, cy + 6.0);
        canvas.solid_round_rect(rounded(pill, 6.0), card_fill(state.light_mode))?;
    }

    let sky = accent(state.light_mode);
    let inactive_base = if state.light_mode {
        rgba(0.059, 0.090, 0.165, 0.24)
    } else {
        rgba(1.0, 1.0, 1.0, 0.24)
    };
    let inactive_hover = if state.light_mode {
        rgba(0.059, 0.090, 0.165, 0.48)
    } else {
        rgba(1.0, 1.0, 1.0, 0.52)
    };

    let dot_h = 4.5;
    let dot_r = dot_h * 0.5;
    let min_w = 5.0;
    let max_w = 16.0;
    let gap = 6.0;

    let p0 = (1.0 - offset).clamp(0.0, 1.0);
    let p1 = offset.clamp(0.0, 1.0);
    let w0 = min_w + (max_w - min_w) * p0;
    let w1 = min_w + (max_w - min_w) * p1;
    let total_w = w0 + gap + w1;
    let left0 = cx - total_w * 0.5;
    let left1 = left0 + w0 + gap;

    let c0 = if p0 > 0.01 {
        lerp_color(inactive_base, sky, p0)
    } else if hovered_page == Some(0) {
        inactive_hover
    } else {
        inactive_base
    };
    let c1 = if p1 > 0.01 {
        lerp_color(inactive_base, sky, p1)
    } else if hovered_page == Some(1) {
        inactive_hover
    } else {
        inactive_base
    };

    canvas.solid_round_rect(
        rounded(rect(left0, cy - dot_r, left0 + w0, cy + dot_r), dot_r),
        c0,
    )?;
    canvas.solid_round_rect(
        rounded(rect(left1, cy - dot_r, left1 + w1, cy + dot_r), dot_r),
        c1,
    )?;

    let _ = palette;
    Ok(())
}

fn aqi_dot_color(aqi: u16, light: bool) -> D2D1_COLOR_F {
    if aqi <= 50 {
        if light { rgb(0x05, 0x96, 0x69) } else { EMERALD }
    } else if aqi <= 100 {
        if light { rgb(0xd9, 0x77, 0x06) } else { AMBER }
    } else if light {
        rgb(0xe1, 0x1d, 0x48)
    } else {
        ROSE
    }
}

fn uv_color(uv: f32, light: bool) -> D2D1_COLOR_F {
    if uv < 3.0 {
        if light { rgb(0x05, 0x96, 0x69) } else { EMERALD }
    } else if uv < 6.0 {
        if light { rgb(0xd9, 0x77, 0x06) } else { AMBER }
    } else if light {
        rgb(0xe1, 0x1d, 0x48)
    } else {
        ROSE
    }
}

/// 绘制矢量天气图标（保留天气本身的色彩层次，与克制中性底面形成对比）
fn draw_weather_icon(
    canvas: &Canvas,
    code: u16,
    is_day: bool,
    x: f32,
    y: f32,
    size: f32,
) -> Result<()> {
    let s = size / 48.0;
    let pt = |px: f32, py: f32| D2D_POINT_2F {
        x: x + px * s,
        y: y + py * s,
    };
    match wmo_code_kind(code) {
        WmoKind::Clear => {
            if is_day {
                canvas.radial_ellipse(
                    pt(24.0, 24.0),
                    10.5 * s,
                    10.5 * s,
                    rgb(0xfd, 0xe0, 0x47),
                    rgb(0xf5, 0x9e, 0x0b),
                )?;
                let rays = [
                    (24.0, 5.0, 24.0, 9.5),
                    (24.0, 38.5, 24.0, 43.0),
                    (5.0, 24.0, 9.5, 24.0),
                    (38.5, 24.0, 43.0, 24.0),
                    (10.6, 10.6, 13.6, 13.6),
                    (34.4, 34.4, 37.4, 37.4),
                    (37.4, 10.6, 34.4, 13.6),
                    (13.6, 34.4, 10.6, 37.4),
                ];
                for (x0, y0, x1, y1) in rays {
                    canvas.stroke_line(pt(x0, y0), pt(x1, y1), (2.4 * s).max(1.2), AMBER)?;
                }
            } else {
                canvas.radial_ellipse(
                    pt(23.0, 25.0),
                    12.0 * s,
                    12.0 * s,
                    rgb(0xe2, 0xe8, 0xf0),
                    rgb(0x94, 0xa3, 0xb8),
                )?;
                canvas.fill_circle(pt(29.0, 19.0), 9.5 * s, rgba(0.08, 0.09, 0.11, 0.92))?;
                canvas.fill_circle(pt(35.0, 13.0), (1.8 * s).max(1.0), rgb(0xcb, 0xd5, 0xe1))?;
                canvas.fill_circle(pt(39.0, 18.5), (1.2 * s).max(0.8), rgb(0xcb, 0xd5, 0xe1))?;
            }
        }
        WmoKind::Rain | WmoKind::Storm => {
            draw_cloud_shape(
                canvas,
                x,
                y - 2.0 * s,
                size,
                rgb(0xcb, 0xd5, 0xe1),
                rgb(0x64, 0x74, 0x8b),
            )?;
            let drops = [
                (17.0, 33.5, 15.0, 40.5),
                (24.0, 33.5, 22.0, 41.5),
                (31.0, 33.5, 29.0, 40.5),
            ];
            for (x0, y0, x1, y1) in drops {
                canvas.stroke_line(pt(x0, y0), pt(x1, y1), (2.4 * s).max(1.2), SKY_DARK)?;
            }
            if wmo_code_kind(code) == WmoKind::Storm {
                canvas.stroke_polyline(
                    &[
                        (x + 25.0 * s, y + 26.0 * s),
                        (x + 21.0 * s, y + 34.0 * s),
                        (x + 26.0 * s, y + 34.0 * s),
                        (x + 22.5 * s, y + 42.0 * s),
                    ],
                    (2.2 * s).max(1.1),
                    AMBER,
                )?;
            }
        }
        WmoKind::Snow => {
            draw_cloud_shape(
                canvas,
                x,
                y - 2.0 * s,
                size,
                rgb(0xf1, 0xf5, 0xf9),
                rgb(0x94, 0xa3, 0xb8),
            )?;
            for (cx, cy) in [(16.5, 37.5), (24.0, 40.0), (31.5, 37.5)] {
                canvas.fill_circle(pt(cx, cy), (2.0 * s).max(1.0), rgb(0xe0, 0xf2, 0xfe))?;
            }
        }
        WmoKind::Cloudy | WmoKind::Overcast => {
            if is_day && wmo_code_kind(code) == WmoKind::Cloudy {
                canvas.fill_circle(pt(31.0, 16.5), 7.2 * s, AMBER)?;
            }
            draw_cloud_shape(
                canvas,
                x,
                y,
                size,
                rgb(0xf1, 0xf5, 0xf9),
                rgb(0x94, 0xa3, 0xb8),
            )?;
        }
    }
    Ok(())
}

fn draw_cloud_shape(
    canvas: &Canvas,
    x: f32,
    y: f32,
    size: f32,
    top_color: D2D1_COLOR_F,
    bottom_color: D2D1_COLOR_F,
) -> Result<()> {
    let s = size / 48.0;
    let base = rect(x + 8.5 * s, y + 20.0 * s, x + 39.5 * s, y + 33.5 * s);
    let stops = [
        D2D1_GRADIENT_STOP { position: 0.0, color: top_color },
        D2D1_GRADIENT_STOP { position: 1.0, color: bottom_color },
    ];
    canvas.fill_circle(
        D2D_POINT_2F { x: x + 21.5 * s, y: y + 20.5 * s },
        9.0 * s,
        top_color,
    )?;
    canvas.fill_circle(
        D2D_POINT_2F { x: x + 31.5 * s, y: y + 23.0 * s },
        6.8 * s,
        lerp_color(top_color, bottom_color, 0.25),
    )?;
    canvas.linear_round_rect(
        rounded(base, 6.8 * s),
        D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: D2D_POINT_2F { x: base.left, y: base.top },
            endPoint: D2D_POINT_2F { x: base.left, y: base.bottom },
        },
        &stops,
    )
}

fn draw_pin_icon(
    canvas: &Canvas,
    x: f32,
    y: f32,
    size: f32,
    color: D2D1_COLOR_F,
    hole_color: D2D1_COLOR_F,
) -> Result<()> {
    let cx = x + size * 0.5;
    let cy = y + size * 0.38;
    canvas.fill_circle(D2D_POINT_2F { x: cx, y: cy }, size * 0.32, color)?;
    canvas.fill_polygon(
        &[
            D2D_POINT_2F { x: cx - size * 0.25, y: cy + size * 0.14 },
            D2D_POINT_2F { x: cx + size * 0.25, y: cy + size * 0.14 },
            D2D_POINT_2F { x: cx, y: y + size * 0.94 },
        ],
        color,
    )?;
    canvas.fill_circle(D2D_POINT_2F { x: cx, y: cy }, size * 0.12, hole_color)
}

fn draw_refresh_icon(canvas: &Canvas, x: f32, y: f32, size: f32, color: D2D1_COLOR_F) -> Result<()> {
    let cx = x + size * 0.5;
    let cy = y + size * 0.5;
    let r = size * 0.36;
    canvas.stroke_circle(D2D_POINT_2F { x: cx, y: cy }, r, 1.3, color)?;
    canvas.stroke_line(
        D2D_POINT_2F { x: cx + r * 0.4, y: cy - r * 1.1 },
        D2D_POINT_2F { x: cx + r * 1.05, y: cy - r * 0.35 },
        1.3,
        color,
    )
}

fn draw_droplet_icon(canvas: &Canvas, x: f32, y: f32, size: f32, color: D2D1_COLOR_F) -> Result<()> {
    let cx = x + size * 0.5;
    canvas.fill_circle(D2D_POINT_2F { x: cx, y: y + size * 0.65 }, size * 0.28, color)?;
    canvas.fill_polygon(
        &[
            D2D_POINT_2F { x: cx, y: y + size * 0.08 },
            D2D_POINT_2F { x: cx - size * 0.26, y: y + size * 0.58 },
            D2D_POINT_2F { x: cx + size * 0.26, y: y + size * 0.58 },
        ],
        color,
    )
}

fn draw_wind_arrow(
    canvas: &Canvas,
    cx: f32,
    cy: f32,
    r: f32,
    deg: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    canvas.with_rotation(cx, cy, deg, || {
        canvas.stroke_line(
            D2D_POINT_2F { x: cx, y: cy + r },
            D2D_POINT_2F { x: cx, y: cy - r },
            1.3,
            color,
        )?;
        canvas.stroke_polyline(
            &[
                (cx - r * 0.65, cy - r * 0.25),
                (cx, cy - r),
                (cx + r * 0.65, cy - r * 0.25),
            ],
            1.3,
            color,
        )
    })
}

fn draw_mini_sun_icon(canvas: &Canvas, cx: f32, cy: f32, r: f32, color: D2D1_COLOR_F) -> Result<()> {
    canvas.stroke_circle(D2D_POINT_2F { x: cx, y: cy }, r * 0.55, 1.3, color)?;
    for i in 0..8 {
        let rad = (i as f32 * 45.0).to_radians();
        let (s, c) = rad.sin_cos();
        canvas.stroke_line(
            D2D_POINT_2F { x: cx + c * r * 0.85, y: cy + s * r * 0.85 },
            D2D_POINT_2F { x: cx + c * r * 1.15, y: cy + s * r * 1.15 },
            1.1,
            color,
        )?;
    }
    Ok(())
}

fn draw_sunrise_icon(canvas: &Canvas, x: f32, y: f32, size: f32, color: D2D1_COLOR_F) -> Result<()> {
    let cx = x + size * 0.5;
    let base_y = y + size * 0.78;
    canvas.stroke_line(
        D2D_POINT_2F { x: x + 1.0, y: base_y },
        D2D_POINT_2F { x: x + size - 1.0, y: base_y },
        1.2,
        color,
    )?;
    canvas.stroke_circle(D2D_POINT_2F { x: cx, y: base_y - 1.0 }, size * 0.24, 1.2, color)?;
    canvas.stroke_line(
        D2D_POINT_2F { x: cx, y: y + 1.0 },
        D2D_POINT_2F { x: cx, y: y + size * 0.34 },
        1.2,
        color,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_core::config::Island;
    use std::time::Duration;

    fn sample_weather() -> WeatherSnapshot {
        WeatherSnapshot {
            city: "深圳".into(),
            latitude: 22.54,
            longitude: 114.05,
            temp_c: 18.0,
            feels_like_c: 18.0,
            condition: "晴朗".into(),
            humidity: 82,
            wind_speed_kmh: 15.0,
            wind_direction_deg: 45.0,
            uv_index: 0.0,
            aqi: Some(73),
            pm2_5: Some(22.0),
            sunrise: "06:54".into(),
            sunset: "17:40".into(),
            updated_at: "23:01".into(),
            code: 0,
            is_night: true,
            slots: (0..7)
                .map(|i| WeatherForecastSlot {
                    hour: format!("{:02}:00", (i * 3) % 24),
                    temp_c: 17.0 + i as f32,
                    code: 0,
                    precip_prob: if i == 2 { 30 } else { 0 },
                    is_night: i < 2,
                })
                .collect(),
            daily: ["今天", "明天", "周二", "周三", "周四"]
                .into_iter()
                .map(|day| WeatherDailySlot {
                    day: day.into(),
                    code: 1,
                    precip_prob: 20,
                    min_c: 14.0,
                    max_c: 24.0,
                    sunrise: "06:54".into(),
                    sunset: "17:40".into(),
                    uv_max: 5.0,
                })
                .collect(),
            error: None,
        }
    }

    #[test]
    fn two_page_layout_gives_daily_rows_and_metrics_room() {
        let area = rect(0.0, 0.0, 480.0, 232.0);
        let layout = WeatherLayout::compute(area, 7, LayoutTier::Standard);

        let daily_row_h = (layout.daily_area.bottom - layout.daily_area.top) / 5.0;
        assert!(
            daily_row_h >= 20.0,
            "5-day forecast row height should be spacious, got {daily_row_h}"
        );

        let [m0, m1, m2, m3] = layout.metrics;
        assert!(m0.right < m1.left);
        assert!(m0.bottom < m2.top);
        assert!(m2.right < m3.left);
        assert!(m1.bottom < m3.top);
        assert!(m3.bottom <= layout.viewport.bottom + 0.5);
        assert!(m0.bottom - m0.top >= 60.0);
    }

    #[test]
    fn weather_pager_hit_test_and_spring_transition() {
        let mut state = IslandState::new(&Island::default());
        state.weather = Some(sample_weather());
        let area = rect(0.0, 0.0, 480.0, 232.0);
        let layout = WeatherLayout::compute(area, 7, LayoutTier::Standard);

        let dot0 = layout.pager_dots[0];
        let dot1 = layout.pager_dots[1];
        assert_eq!(
            hit_test(&state, area, LayoutTier::Standard, (dot0.left + dot0.right) * 0.5, (dot0.top + dot0.bottom) * 0.5),
            Some(IslandHit::WeatherPage(0))
        );
        assert_eq!(
            hit_test(&state, area, LayoutTier::Standard, (dot1.left + dot1.right) * 0.5, (dot1.top + dot1.bottom) * 0.5),
            Some(IslandHit::WeatherPage(1))
        );

        let tab_daily = layout.tab_daily;
        let tab_x = (tab_daily.left + tab_daily.right) * 0.5;
        let tab_y = (tab_daily.top + tab_daily.bottom) * 0.5;
        assert_eq!(hit_test(&state, area, LayoutTier::Standard, tab_x, tab_y), Some(IslandHit::WeatherTab(true)));

        // Switch to Page 2: spring animates and Page 1 tabs are no longer hit-tested.
        state.set_mode(IslandMode::Expanded);
        state.advance(Duration::from_secs(1));
        state.set_weather_page(1);
        assert_eq!(state.weather_page(), 1);
        assert!(state.is_animating());
        assert_eq!(hit_test(&state, area, LayoutTier::Standard, tab_x, tab_y), None);

        state.advance(Duration::from_millis(50));
        assert!((0.0..1.0).contains(&state.weather_page_offset()));
        state.advance(Duration::from_secs(1));
        assert!((state.weather_page_offset() - 1.0).abs() < 0.005);
    }
}
