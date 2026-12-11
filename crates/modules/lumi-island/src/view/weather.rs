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
    header: D2D_RECT_F,
    refresh_btn: D2D_RECT_F,
    forecast_card: D2D_RECT_F,
    tab_hourly: D2D_RECT_F,
    tab_daily: D2D_RECT_F,
    forecast_subtitle: D2D_RECT_F,
    curve_area: D2D_RECT_F,
    hourly_nodes: Vec<D2D_RECT_F>,
    daily_area: D2D_RECT_F,
    metrics: [D2D_RECT_F; 4],
    compact: bool,
}

impl WeatherLayout {
    fn compute(area: D2D_RECT_F, hourly_count: usize) -> Self {
        let w = (area.right - area.left).max(120.0);
        let h = (area.bottom - area.top).max(120.0);
        let compact = h < 208.0;

        // 统一 4px 栅格：区段间距 8px（紧凑 4px），底部指标卡留足垂直呼吸感。
        let gap = if compact { 4.0 } else { 8.0 };
        let header_h = if compact { 36.0 } else { 44.0 };
        let metrics_h = if compact { 48.0 } else { 60.0 };
        let header = rect(area.left + 4.0, area.top, area.right - 4.0, area.top + header_h);
        let metrics_top = (area.bottom - metrics_h).max(header.bottom + gap + 64.0);
        let forecast_card = rect(
            area.left,
            header.bottom + gap,
            area.right,
            (metrics_top - gap).max(header.bottom + gap + 56.0),
        );

        let refresh_w = 56.0;
        let refresh_h = if compact { 16.0 } else { 18.0 };
        let refresh_btn = rect(
            header.right - refresh_w,
            header.bottom - refresh_h,
            header.right,
            header.bottom,
        );

        // 预报卡片内部：外圆角 12px、内边距 12px/8px，嵌套控件圆角 8px/6px。
        let f_pad_x = if compact { 8.0 } else { 12.0 };
        let f_pad_y = if compact { 6.0 } else { 8.0 };
        let tab_h = if compact { 18.0 } else { 20.0 };
        let tab_y = forecast_card.top + f_pad_y;
        let tab_w1 = if compact { 48.0 } else { 52.0 };
        let tab_w2 = if compact { 52.0 } else { 56.0 };
        let tab_hourly = rect(
            forecast_card.left + f_pad_x + 2.0,
            tab_y + 2.0,
            forecast_card.left + f_pad_x + 2.0 + tab_w1,
            tab_y + 2.0 + tab_h,
        );
        let tab_daily = rect(
            tab_hourly.right + 2.0,
            tab_y + 2.0,
            tab_hourly.right + 2.0 + tab_w2,
            tab_y + 2.0 + tab_h,
        );
        let forecast_subtitle = rect(
            tab_daily.right + 12.0,
            tab_y + 2.0,
            forecast_card.right - f_pad_x,
            tab_y + 2.0 + tab_h,
        );

        let body_top = tab_hourly.bottom + if compact { 4.0 } else { 8.0 };
        let body_bottom = forecast_card.bottom - f_pad_y;
        let body_h = (body_bottom - body_top).max(24.0);
        let curve_h = if compact {
            (body_h * 0.34).clamp(16.0, 26.0)
        } else {
            (body_h * 0.40).clamp(24.0, 44.0)
        };
        let curve_area = rect(
            forecast_card.left + f_pad_x,
            body_top,
            forecast_card.right - f_pad_x,
            body_top + curve_h,
        );
        let nodes_top = curve_area.bottom + 4.0;
        let n = hourly_count.clamp(1, 7);
        let col_w = (curve_area.right - curve_area.left) / n as f32;
        let hourly_nodes = (0..n)
            .map(|i| {
                let x = curve_area.left + i as f32 * col_w;
                rect(x, nodes_top, x + col_w, body_bottom)
            })
            .collect();

        let daily_area = rect(
            forecast_card.left + f_pad_x,
            body_top,
            forecast_card.right - f_pad_x,
            body_bottom,
        );

        // 底部 4 列环境指标卡，统一 8px 间距。
        let m_gap = if compact { 4.0 } else { 8.0 };
        let m_w = (w - m_gap * 3.0) / 4.0;
        let metrics = std::array::from_fn(|i| {
            let x = area.left + i as f32 * (m_w + m_gap);
            rect(x, metrics_top, x + m_w, area.bottom)
        });

        Self {
            header,
            refresh_btn,
            forecast_card,
            tab_hourly,
            tab_daily,
            forecast_subtitle,
            curve_area,
            hourly_nodes,
            daily_area,
            metrics,
            compact,
        }
    }
}

pub(super) fn hit_test(
    state: &IslandState,
    area: D2D_RECT_F,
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

    let layout = WeatherLayout::compute(area, weather.slots.len().max(1));
    if contains(layout.tab_hourly, x, y) {
        return Some(IslandHit::WeatherTab(false));
    }
    if contains(layout.tab_daily, x, y) {
        return Some(IslandHit::WeatherTab(true));
    }
    if contains(layout.refresh_btn, x, y)
        || (contains(layout.header, x, y) && x >= layout.header.right - 90.0)
    {
        return Some(IslandHit::RefreshWeather);
    }
    if !state.weather_daily_tab {
        for (idx, node) in layout.hourly_nodes.iter().enumerate() {
            if contains(*node, x, y) {
                return Some(IslandHit::WeatherHourlyNode(idx));
            }
        }
    }
    None
}

pub(super) fn draw(
    canvas: &Canvas,
    state: &IslandState,
    area: D2D_RECT_F,
    palette: &Palette,
) -> Result<()> {
    let Some(weather) = state.weather.as_ref().filter(|_| state.weather_enabled) else {
        canvas.solid_round_rect(rounded(area, 12.0), card_fill(state.light_mode))?;
        canvas.stroke_round_rect(rounded(area, 12.0), card_border(state.light_mode), 1.0)?;
        let label = if state.weather_enabled {
            "正在获取实时天气…"
        } else {
            "天气监控已关闭（可在设置中心开启）"
        };
        return canvas.label(label, area, 12.0, palette.muted);
    };
    if let Some(error) = weather
        .error
        .as_deref()
        .filter(|_| weather.slots.is_empty())
    {
        canvas.solid_round_rect(rounded(area, 12.0), card_fill(state.light_mode))?;
        canvas.stroke_round_rect(rounded(area, 12.0), card_border(state.light_mode), 1.0)?;
        return canvas.label(error, area, 12.0, palette.muted);
    }

    let layout = WeatherLayout::compute(area, weather.slots.len().max(1));

    // 1. 顶部主信息区（无背景色光污染，直接融入灵动岛中性底面）
    draw_header(canvas, state, weather, &layout, palette)?;

    // 2. 中部预报主视觉区（24小时温度走势曲线 / 未来5天温差条）
    draw_forecast_card(canvas, state, weather, &layout, palette)?;

    // 3. 底部 4 列环境指标卡（湿度 / 风力 / 紫外线 / 日出日落）
    draw_metrics(canvas, state, weather, &layout, palette)?;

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
    let temp_font = if compact { 28.0 } else { 36.0 };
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
    let icon_size = if compact { 26.0 } else { 34.0 };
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
        if compact { 11.5 } else { 13.0 },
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
        if compact { 10.0 } else { 11.0 },
        palette.muted,
    )?;

    // 右侧顶部：克制中性定位针 + 城市名
    let city_font = if compact { 11.5 } else { 13.0 };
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
        "重试"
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
    let radius = if layout.compact { 10.0 } else { 12.0 };
    canvas.solid_round_rect(rounded(card, radius), card_fill(state.light_mode))?;
    canvas.stroke_round_rect(rounded(card, radius), card_border(state.light_mode), 1.0)?;

    // Tab 切换轨道：克制提亮面 + 细描边，无刺眼实心色块。
    let track = rect(
        layout.tab_hourly.left - 2.0,
        layout.tab_hourly.top - 2.0,
        layout.tab_daily.right + 2.0,
        layout.tab_daily.bottom + 2.0,
    );
    let track_bg = if state.light_mode {
        rgba(0.059, 0.090, 0.165, 0.06)
    } else {
        rgba(0.0, 0.0, 0.0, 0.24)
    };
    canvas.solid_round_rect(rounded(track, 8.0), track_bg)?;

    let active_rect = if state.weather_daily_tab {
        layout.tab_daily
    } else {
        layout.tab_hourly
    };
    let active_fill = if state.light_mode {
        palette.tab_active
    } else {
        rgba(1.0, 1.0, 1.0, 0.12)
    };
    canvas.solid_round_rect(rounded(active_rect, 6.0), active_fill)?;
    canvas.stroke_round_rect(rounded(active_rect, 6.0), card_border(state.light_mode), 1.0)?;

    let tab_font = if layout.compact { 10.0 } else { 11.0 };
    let hourly_fg = if !state.weather_daily_tab {
        palette.ink
    } else if state.hovered_hit == Some(IslandHit::WeatherTab(false)) {
        palette.ink80
    } else {
        palette.muted
    };
    let daily_fg = if state.weather_daily_tab {
        palette.ink
    } else if state.hovered_hit == Some(IslandHit::WeatherTab(true)) {
        palette.ink80
    } else {
        palette.muted
    };
    canvas.label("24小时", layout.tab_hourly, tab_font, hourly_fg)?;
    canvas.label("未来5天", layout.tab_daily, tab_font, daily_fg)?;

    // 右侧详情仅在悬停具体时间节点时浮现，避免平时出现“悬停查看…”教学噪音文案。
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
    }

    if state.weather_daily_tab {
        draw_daily_view(canvas, state, &weather.daily, layout, palette)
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
    let pad_top = 4.0;
    let pad_bot = 4.0;
    let usable_h = (curve.bottom - curve.top - pad_top - pad_bot).max(6.0);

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
    canvas.stroke_linear_bezier(&points, 2.0, &line_stops)?;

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
        let r = if is_active { 3.6 } else { 2.0 };
        if is_active {
            canvas.fill_circle(D2D_POINT_2F { x, y }, r, rgb(0xff, 0xff, 0xff))?;
            canvas.stroke_circle(D2D_POINT_2F { x, y }, r, 1.6, sky)?;
        } else {
            canvas.fill_circle(D2D_POINT_2F { x, y }, r, sky)?;
        }
    }

    // 底部 7 个节点列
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

        let nh = node.bottom - node.top;
        let time_h = (nh * 0.28).clamp(12.0, 15.0);
        let time_color = if i == active_idx {
            sky
        } else {
            palette.muted
        };
        canvas.label(
            &slot.hour,
            rect(node.left, node.top, node.right, node.top + time_h),
            if compact { 9.5 } else { 10.0 },
            time_color,
        )?;

        let icon_s = if compact { 14.0 } else { 18.0 };
        let icon_x = (node.left + node.right - icon_s) * 0.5;
        let icon_y = node.top + time_h + if compact { 1.0 } else { 2.0 };
        draw_weather_icon(canvas, slot.code, !slot.is_night, icon_x, icon_y, icon_s)?;

        let temp_top = icon_y + icon_s + if compact { 0.5 } else { 2.0 };
        let temp_h = if compact { 13.0 } else { 16.0 };
        let temp_str = format!("{}°", format_temp(slot.temp_c, fahr));
        canvas.label(
            &temp_str,
            rect(node.left, temp_top, node.right, (temp_top + temp_h).min(node.bottom)),
            if compact { 10.5 } else { 11.5 },
            if i == active_idx { palette.ink } else { palette.ink80 },
        )?;

        if slot.precip_prob > 0 && !compact && node.bottom - (temp_top + temp_h) >= 10.0 {
            canvas.label_regular(
                &format!("{}%", slot.precip_prob),
                rect(node.left, temp_top + temp_h, node.right, node.bottom),
                9.5,
                sky,
            )?;
        }
    }
    Ok(())
}

fn draw_daily_view(
    canvas: &Canvas,
    state: &IslandState,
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

    for (idx, day) in daily[..count].iter().enumerate() {
        let top = area.top + idx as f32 * row_h;
        let bottom = top + row_h;
        let cy = (top + bottom) * 0.5;

        // 列宽分配：[星期 36] [图标 24] [降水 32] [低温 28] [单色温差条 flex] [高温 28]
        let x0 = area.left;
        let x1 = x0 + 36.0;
        let x2 = x1 + 24.0;
        let x3 = x2 + 32.0;
        let x4 = x3 + 28.0;
        let x5 = (area.right - 28.0).max(x4 + 40.0);

        let day_color = if idx == 0 { palette.ink } else { palette.ink80 };
        canvas.label_left(
            &day.day,
            rect(x0, top, x1, bottom),
            if compact { 10.5 } else { 11.0 },
            day_color,
        )?;

        let icon_s = if compact { 14.0 } else { 16.0 };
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
                rect(x2, top, x3, bottom),
                9.5,
                sky,
            )?;
        }

        let min_str = format!("{}°", format_temp(day.min_c, fahr));
        canvas.label_right(
            &min_str,
            rect(x3, top, x4 - 4.0, bottom),
            if compact { 10.5 } else { 11.0 },
            palette.muted,
        )?;

        let bar_h = 4.0;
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

        let max_str = format!("{}°", format_temp(day.max_c, fahr));
        canvas.label_right(
            &max_str,
            rect(x5, top, area.right, bottom),
            if compact { 10.5 } else { 11.0 },
            palette.ink,
        )?;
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
    let radius = if compact { 10.0 } else { 12.0 };
    let pad_x = if compact { 8.0 } else { 12.0 };
    let pad_y = if compact { 6.0 } else { 8.0 };
    let title_font = if compact { 9.5 } else { 10.0 };
    let val_font = if compact { 13.0 } else { 15.0 };
    let desc_font = if compact { 9.0 } else { 10.0 };
    let head_h = if compact { 12.0 } else { 14.0 };
    let val_h = if compact { 15.0 } else { 18.0 };

    for card in layout.metrics {
        canvas.solid_round_rect(rounded(card, radius), card_fill(state.light_mode))?;
        canvas.stroke_round_rect(rounded(card, radius), card_border(state.light_mode), 1.0)?;
    }

    // 1. 湿度
    let c0 = layout.metrics[0];
    let val_top = c0.top + pad_y + head_h + 2.0;
    let desc_top = val_top + val_h + 1.0;
    canvas.label_left_regular(
        "湿度",
        rect(c0.left + pad_x, c0.top + pad_y, c0.right - 20.0, c0.top + pad_y + head_h),
        title_font,
        palette.muted,
    )?;
    draw_droplet_icon(
        canvas,
        c0.right - pad_x - 10.0,
        c0.top + pad_y + 1.0,
        10.0,
        palette.muted,
    )?;
    canvas.label_left(
        &format!("{}%", weather.humidity),
        rect(c0.left + pad_x, val_top, c0.right - pad_x, val_top + val_h),
        val_font,
        palette.ink,
    )?;
    if c0.bottom - pad_y - desc_top >= 8.0 {
        canvas.label_left_regular(
            humidity_desc(weather.humidity),
            rect(c0.left + pad_x, desc_top, c0.right - pad_x, c0.bottom - pad_y + 2.0),
            desc_font,
            palette.muted,
        )?;
    }

    // 2. 风力
    let c1 = layout.metrics[1];
    canvas.label_left_regular(
        "风力",
        rect(c1.left + pad_x, c1.top + pad_y, c1.right - 20.0, c1.top + pad_y + head_h),
        title_font,
        palette.muted,
    )?;
    draw_wind_arrow(
        canvas,
        c1.right - pad_x - 5.0,
        c1.top + pad_y + 6.0,
        4.5,
        weather.wind_direction_deg,
        palette.muted,
    )?;
    let wind_val = if state.weather_wind_kmh {
        format!("{} km/h", weather.wind_speed_kmh.round() as i32)
    } else {
        format!("{} 级", wind_beaufort_level(weather.wind_speed_kmh))
    };
    canvas.label_left(
        &wind_val,
        rect(c1.left + pad_x, val_top, c1.right - pad_x, val_top + val_h),
        if state.weather_wind_kmh && compact { 12.0 } else { val_font },
        palette.ink,
    )?;
    if c1.bottom - pad_y - desc_top >= 8.0 {
        let dir_desc = format!(
            "{} · {}",
            wind_direction_zh(weather.wind_direction_deg),
            wind_level_zh(weather.wind_speed_kmh)
        );
        canvas.label_left_regular(
            &dir_desc,
            rect(c1.left + pad_x, desc_top, c1.right - pad_x, c1.bottom - pad_y + 2.0),
            desc_font,
            palette.muted,
        )?;
    }

    // 3. 紫外线（去掉荧光色底块，改为静谧语义文字）
    let c2 = layout.metrics[2];
    canvas.label_left_regular(
        "紫外线",
        rect(c2.left + pad_x, c2.top + pad_y, c2.right - 20.0, c2.top + pad_y + head_h),
        title_font,
        palette.muted,
    )?;
    draw_mini_sun_icon(
        canvas,
        c2.right - pad_x - 5.0,
        c2.top + pad_y + 6.0,
        4.5,
        palette.muted,
    )?;
    let (uv_label, uv_desc) = uv_meta(weather.uv_index);
    let uv_str = format!("{:.1}", weather.uv_index);
    let uv_w = canvas.label_width_semibold(&uv_str, val_font)?;
    canvas.label_left(
        &uv_str,
        rect(c2.left + pad_x, val_top, c2.left + pad_x + uv_w + 4.0, val_top + val_h),
        val_font,
        palette.ink,
    )?;
    let uv_fg = uv_color(weather.uv_index, state.light_mode);
    let label_x = c2.left + pad_x + uv_w + 6.0;
    if label_x + 12.0 <= c2.right - pad_x {
        canvas.label_left(
            uv_label,
            rect(label_x, val_top + 2.0, c2.right - pad_x, val_top + val_h),
            10.0,
            uv_fg,
        )?;
    }
    if c2.bottom - pad_y - desc_top >= 8.0 {
        canvas.label_left_regular(
            uv_desc,
            rect(c2.left + pad_x, desc_top, c2.right - pad_x, c2.bottom - pad_y + 2.0),
            desc_font,
            palette.muted,
        )?;
    }

    // 4. 日出 / 日落（与前三张卡保持统一三段纵向节奏）
    let c3 = layout.metrics[3];
    canvas.label_left_regular(
        "日出 / 日落",
        rect(c3.left + pad_x, c3.top + pad_y, c3.right - 20.0, c3.top + pad_y + head_h),
        title_font,
        palette.muted,
    )?;
    draw_sunrise_icon(
        canvas,
        c3.right - pad_x - 10.0,
        c3.top + pad_y + 1.0,
        10.0,
        palette.muted,
    )?;
    let time_font = if compact { 10.0 } else { 11.5 };
    canvas.label_left(
        &weather.sunrise,
        rect(c3.left + pad_x, val_top + 1.0, c3.right - pad_x, val_top + val_h),
        time_font,
        palette.ink,
    )?;
    canvas.label_right(
        &weather.sunset,
        rect(c3.left + pad_x, val_top + 1.0, c3.right - pad_x, val_top + val_h),
        time_font,
        palette.ink80,
    )?;

    // 极简日照进度条（单色轨道 + 当前日照节点）
    let bar_h = 4.0;
    let bar_y = desc_top + ((c3.bottom - pad_y - desc_top) - bar_h).max(0.0) * 0.5;
    let track = rect(c3.left + pad_x, bar_y, c3.right - pad_x, bar_y + bar_h);
    let track_bg = if state.light_mode {
        rgba(0.059, 0.090, 0.165, 0.09)
    } else {
        rgba(1.0, 1.0, 1.0, 0.10)
    };
    canvas.solid_round_rect(rounded(track, bar_h * 0.5), track_bg)?;
    let progress = sun_progress(&weather.sunrise, &weather.sunset, weather.is_night);
    let track_w = (track.right - track.left).max(bar_h);
    let fill_w = (track_w * progress).max(bar_h);
    let fill = rect(track.left, track.top, (track.left + fill_w).min(track.right), track.bottom);
    let sun_color = if state.light_mode {
        rgb(0xd9, 0x77, 0x06)
    } else {
        AMBER
    };
    canvas.solid_round_rect(rounded(fill, bar_h * 0.5), with_alpha(sun_color, 0.75))?;
    canvas.fill_circle(
        D2D_POINT_2F {
            x: fill.right.min(track.right - 2.0).max(track.left + 2.0),
            y: bar_y + bar_h * 0.5,
        },
        2.5,
        sun_color,
    )?;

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
