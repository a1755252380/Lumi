//! 桌面和独立编辑面板共享原生绘图，预览不启动第二套数据采集。
use crate::canvas::Canvas;
use lumi_core::{
    config::DesktopWidgets,
    event::{MediaSessionInfo, WeatherSnapshot, WirelessDevice},
};
use windows::Win32::{
    Graphics::Direct2D::{
        Common::{D2D_POINT_2F, D2D_RECT_F, D2D1_COLOR_F, D2D1_GRADIENT_STOP},
        D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
    },
    System::SystemInformation::GetLocalTime,
};
#[derive(Clone, Copy)]
struct Surface<'a> {
    material: &'a str,
    alpha: f32,
}
pub fn rgba(rgb: [u8; 3], a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: f32::from(rgb[0]) / 255.0,
        g: f32::from(rgb[1]) / 255.0,
        b: f32::from(rgb[2]) / 255.0,
        a,
    }
}

fn draw_glass_card(
    canvas: &Canvas,
    bounds: D2D_RECT_F,
    radius: f32,
    light: bool,
    refraction: Surface,
) -> windows::core::Result<()> {
    let rr = D2D1_ROUNDED_RECT {
        rect: bounds,
        radiusX: radius,
        radiusY: radius,
    };
    if refraction.material == "clear" {
        return Ok(());
    }
    if refraction.material == "solid" {
        return canvas.solid_round_rect(
            rr,
            rgba(
                if light { [248, 248, 251] } else { [32, 33, 40] },
                refraction.alpha,
            ),
        );
    }
    let dir = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
        startPoint: D2D_POINT_2F {
            x: bounds.left,
            y: bounds.top,
        },
        endPoint: D2D_POINT_2F {
            x: bounds.right,
            y: bounds.bottom,
        },
    };
    let mut stops = if light {
        [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: rgba([255, 255, 255], 0.72),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: rgba([238, 243, 252], 0.56),
            },
        ]
    } else {
        [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: rgba([26, 30, 42], 0.66),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: rgba([15, 18, 26], 0.54),
            },
        ]
    };
    for stop in &mut stops {
        stop.color.a *= refraction.alpha;
    }
    canvas.linear_round_rect(rr, dir, &stops)?;
    if refraction.material == "liquid" {
        let rim = if light {
            [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: rgba([255, 255, 255], 0.85),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.5,
                    color: rgba([203, 213, 225], 0.22),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: rgba([125, 211, 252], 0.42),
                },
            ]
        } else {
            [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: rgba([255, 255, 255], 0.36),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.5,
                    color: rgba([255, 255, 255], 0.08),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: rgba([56, 189, 248], 0.28),
                },
            ]
        };
        canvas.stroke_linear_round_rect(rr, dir, &rim, 1.1)?;
    } else {
        canvas.stroke_round_rect(
            rr,
            rgba([255, 255, 255], if light { 0.45 } else { 0.14 }),
            1.0,
        )?;
    }
    Ok(())
}

fn draw_clock_widget(
    canvas: &Canvas,
    width: f32,
    height: f32,
    cfg: &DesktopWidgets,
    light: bool,
    refraction: Surface,
) -> windows::core::Result<()> {
    let time = unsafe { GetLocalTime() };
    let time_str = if cfg.clock_show_seconds {
        format!("{:02}:{:02}:{:02}", time.wHour, time.wMinute, time.wSecond)
    } else {
        format!("{:02}:{:02}", time.wHour, time.wMinute)
    };
    let weekday = match time.wDayOfWeek {
        0 => "星期日",
        1 => "星期一",
        2 => "星期二",
        3 => "星期三",
        4 => "星期四",
        5 => "星期五",
        _ => "星期六",
    };
    let date_str = format!("{}月{}日 · {}", time.wMonth, time.wDay, weekday);
    let scale = 1.0;
    let cx = width * 0.5;
    let cy = height * 0.5;
    let ink = if light {
        rgba([18, 22, 34], 0.94)
    } else {
        rgba([246, 248, 255], 0.95)
    };
    let sub_ink = if light {
        rgba([45, 55, 72], 0.78)
    } else {
        rgba([203, 213, 225], 0.80)
    };

    match cfg.clock_style.as_str() {
        "flip_card" => {
            let card_w = 108.0 * scale;
            let card_h = 108.0 * scale;
            let gap = 14.0 * scale;
            let left_rect = D2D_RECT_F {
                left: cx - card_w - gap * 0.5,
                top: cy - card_h * 0.5,
                right: cx - gap * 0.5,
                bottom: cy + card_h * 0.5,
            };
            let right_rect = D2D_RECT_F {
                left: cx + gap * 0.5,
                top: cy - card_h * 0.5,
                right: cx + card_w + gap * 0.5,
                bottom: cy + card_h * 0.5,
            };
            draw_glass_card(canvas, left_rect, 20.0 * scale, light, refraction)?;
            draw_glass_card(canvas, right_rect, 20.0 * scale, light, refraction)?;
            canvas.label(&format!("{:02}", time.wHour), left_rect, 54.0 * scale, ink)?;
            canvas.label(
                &format!("{:02}", time.wMinute),
                right_rect,
                54.0 * scale,
                ink,
            )?;
            if cfg.clock_show_seconds {
                canvas.label(
                    &format!("{:02}", time.wSecond),
                    D2D_RECT_F {
                        left: cx - 18.,
                        right: cx + 18.,
                        top: cy - 14.,
                        bottom: cy + 14.,
                    },
                    12.,
                    ink,
                )?;
            }
            if cfg.clock_show_date {
                let date_rect = D2D_RECT_F {
                    left: cx - 180.0 * scale,
                    top: cy + card_h * 0.5 + 10.0 * scale,
                    right: cx + 180.0 * scale,
                    bottom: cy + card_h * 0.5 + 36.0 * scale,
                };
                canvas.label_regular(&date_str, date_rect, 15.0 * scale, sub_ink)?;
            }
        }
        "glass_pill" => {
            let box_w = (if cfg.clock_show_seconds { 310.0 } else { 246.0 }) * scale;
            let box_h = (if cfg.clock_show_date { 112.0 } else { 86.0 }) * scale;
            let card = D2D_RECT_F {
                left: cx - box_w * 0.5,
                top: cy - box_h * 0.5,
                right: cx + box_w * 0.5,
                bottom: cy + box_h * 0.5,
            };
            draw_glass_card(canvas, card, 26.0 * scale, light, refraction)?;
            let time_rect = D2D_RECT_F {
                left: card.left,
                top: card.top + 8.0 * scale,
                right: card.right,
                bottom: card.top + 74.0 * scale,
            };
            canvas.label(&time_str, time_rect, 48.0 * scale, ink)?;
            if cfg.clock_show_date {
                let date_rect = D2D_RECT_F {
                    left: card.left,
                    top: card.top + 74.0 * scale,
                    right: card.right,
                    bottom: card.bottom - 8.0 * scale,
                };
                canvas.label_regular(&date_str, date_rect, 13.5 * scale, sub_ink)?;
            }
        }
        _ => {
            let w = (if cfg.clock_show_seconds { 420.0 } else { 320.0 }) * scale;
            let time_rect = D2D_RECT_F {
                left: cx - w * 0.5,
                top: cy - 52.0 * scale,
                right: cx + w * 0.5,
                bottom: cy + 36.0 * scale,
            };
            let shadow_rect = D2D_RECT_F {
                left: time_rect.left,
                top: time_rect.top + 2.5,
                right: time_rect.right,
                bottom: time_rect.bottom + 2.5,
            };
            canvas.label(&time_str, shadow_rect, 72.0 * scale, rgba([0, 0, 0], 0.24))?;
            canvas.label(&time_str, time_rect, 72.0 * scale, ink)?;
            if cfg.clock_show_date {
                let date_rect = D2D_RECT_F {
                    left: cx - 180.0 * scale,
                    top: cy + 38.0 * scale,
                    right: cx + 180.0 * scale,
                    bottom: cy + 68.0 * scale,
                };
                canvas.label_regular(&date_str, date_rect, 16.0 * scale, sub_ink)?;
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn draw_lyric_widget(
    canvas: &Canvas,
    width: f32,
    height: f32,
    _cfg: &DesktopWidgets,
    media: Option<&MediaSessionInfo>,
    spectrum: &[f32; 8],
    light: bool,
    refraction: Surface,
) -> windows::core::Result<()> {
    let w = 276.0;
    let h = 92.0;
    let cx = width * 0.5;
    let cy = height * 0.5;
    let card = D2D_RECT_F {
        left: cx - w * 0.5,
        top: cy - h * 0.5,
        right: cx + w * 0.5,
        bottom: cy + h * 0.5,
    };
    draw_glass_card(canvas, card, 20.0, light, refraction)?;

    let accent = media.and_then(|m| m.accent_rgb).unwrap_or([99, 102, 241]);
    let disc_center = D2D_POINT_2F {
        x: card.left + 40.0,
        y: (card.top + card.bottom) * 0.5,
    };
    canvas.fill_circle(disc_center, 24.0, rgba(accent, 0.82))?;
    canvas.fill_circle(disc_center, 7.0, rgba([15, 18, 28], 0.9))?;

    let ink = if light {
        rgba([20, 24, 38], 0.94)
    } else {
        rgba([245, 247, 255], 0.95)
    };
    let sub = if light {
        rgba([71, 85, 105], 0.82)
    } else {
        rgba([148, 163, 184], 0.85)
    };
    let (title, artist) = match media {
        Some(m) if !m.title.is_empty() => (
            m.title.as_str(),
            if m.artist.is_empty() {
                "正在播放"
            } else {
                m.artist.as_str()
            },
        ),
        _ => ("等待音乐播放", "连接任意播放器自动同步"),
    };
    canvas.label_left(
        title,
        D2D_RECT_F {
            left: card.left + 76.0,
            top: card.top + 16.0,
            right: card.right - 16.0,
            bottom: card.top + 40.0,
        },
        14.0,
        ink,
    )?;
    canvas.label_left_regular(
        artist,
        D2D_RECT_F {
            left: card.left + 76.0,
            top: card.top + 40.0,
            right: card.right - 16.0,
            bottom: card.top + 60.0,
        },
        11.5,
        sub,
    )?;

    for (i, level) in spectrum.iter().enumerate() {
        let bx = card.left + 76.0 + i as f32 * 10.0;
        let bh = (4.0 + level.clamp(0.0, 1.0) * 14.0).min(18.0);
        let bar = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: bx,
                top: card.bottom - 12.0 - bh,
                right: bx + 5.0,
                bottom: card.bottom - 12.0,
            },
            radiusX: 2.5,
            radiusY: 2.5,
        };
        canvas.solid_round_rect(bar, rgba(accent, 0.85))?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn draw_system_widget(
    canvas: &Canvas,
    width: f32,
    height: f32,
    _cfg: &DesktopWidgets,
    cpu_pct: f32,
    mem_pct: f32,
    light: bool,
    refraction: Surface,
) -> windows::core::Result<()> {
    let w = 232.0;
    let h = 92.0;
    let cx = width * 0.5;
    let cy = height * 0.5;
    let card = D2D_RECT_F {
        left: cx - w * 0.5,
        top: cy - h * 0.5,
        right: cx + w * 0.5,
        bottom: cy + h * 0.5,
    };
    draw_glass_card(canvas, card, 20.0, light, refraction)?;

    let ink = if light {
        rgba([20, 24, 38], 0.92)
    } else {
        rgba([245, 247, 255], 0.94)
    };
    let track = if light {
        rgba([15, 23, 42], 0.12)
    } else {
        rgba([255, 255, 255], 0.12)
    };

    let rows = [
        ("CPU", cpu_pct, [56, 189, 248], card.top + 18.0),
        ("内存", mem_pct, [167, 139, 250], card.top + 52.0),
    ];
    for (label, pct, rgb, top) in rows {
        canvas.label_left(
            label,
            D2D_RECT_F {
                left: card.left + 16.0,
                top,
                right: card.left + 70.0,
                bottom: top + 18.0,
            },
            12.0,
            ink,
        )?;
        let value = if pct.is_finite() {
            format!("{pct:.0}%")
        } else {
            "—".to_owned()
        };
        canvas.label_right(
            &value,
            D2D_RECT_F {
                left: card.right - 64.0,
                top,
                right: card.right - 16.0,
                bottom: top + 18.0,
            },
            12.0,
            ink,
        )?;
        let bar_l = card.left + 16.0;
        let bar_r = card.right - 16.0;
        let bar_top = top + 20.0;
        canvas.solid_round_rect(
            D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: bar_l,
                    top: bar_top,
                    right: bar_r,
                    bottom: bar_top + 6.0,
                },
                radiusX: 3.0,
                radiusY: 3.0,
            },
            track,
        )?;
        if !pct.is_finite() || pct <= 0. {
            continue;
        }
        let fill_w = ((bar_r - bar_l) * (pct / 100.0).clamp(0.02, 1.0)).max(6.0);
        canvas.solid_round_rect(
            D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: bar_l,
                    top: bar_top,
                    right: bar_l + fill_w,
                    bottom: bar_top + 6.0,
                },
                radiusX: 3.0,
                radiusY: 3.0,
            },
            rgba(rgb, 0.90),
        )?;
    }
    Ok(())
}

fn draw_countdown_widget(
    canvas: &Canvas,
    width: f32,
    height: f32,
    cfg: &DesktopWidgets,
    light: bool,
    refraction: Surface,
) -> windows::core::Result<()> {
    let w = 232.0;
    let h = 84.0;
    let cx = width * 0.5;
    let cy = height * 0.5;
    let card = D2D_RECT_F {
        left: cx - w * 0.5,
        top: cy - h * 0.5,
        right: cx + w * 0.5,
        bottom: cy + h * 0.5,
    };
    draw_glass_card(canvas, card, 20.0, light, refraction)?;

    let ink = if light {
        rgba([20, 24, 38], 0.94)
    } else {
        rgba([245, 247, 255], 0.95)
    };
    let accent = if light {
        rgba([14, 116, 144], 0.95)
    } else {
        rgba([125, 211, 252], 0.95)
    };
    let title = if cfg.countdown_title.trim().is_empty() {
        "专注当下"
    } else {
        cfg.countdown_title.trim()
    };
    canvas.label_left(
        title,
        D2D_RECT_F {
            left: card.left + 16.0,
            top: card.top + 14.0,
            right: card.right - 16.0,
            bottom: card.top + 38.0,
        },
        13.5,
        ink,
    )?;

    let subtitle = match days_until(&cfg.countdown_target_date) {
        Some(days) if days > 0 => format!("还有 {days} 天"),
        Some(0) => "就是今天 ✨".to_owned(),
        Some(days) => format!("已过 {} 天", -days),
        None => "保持热爱，奔赴山海".to_owned(),
    };
    canvas.label_left(
        &subtitle,
        D2D_RECT_F {
            left: card.left + 16.0,
            top: card.top + 44.0,
            right: card.right - 16.0,
            bottom: card.bottom - 12.0,
        },
        18.0,
        accent,
    )?;
    Ok(())
}

pub fn days_until(date_str: &str) -> Option<i64> {
    let mut parts = date_str.trim().split('-');
    let y: i32 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    if !(1..=9999).contains(&y)
        || parts.next().is_some()
        || !(1..=12).contains(&m)
        || !(1..=31).contains(&d)
    {
        return None;
    }
    let now = unsafe { GetLocalTime() };
    let target = civil_to_days(y, m, d);
    let next = if m == 12 {
        civil_to_days(y + 1, 1, 1)
    } else {
        civil_to_days(y, m + 1, 1)
    };
    if target >= next {
        return None;
    }
    let today = civil_to_days(
        i32::from(now.wYear),
        u32::from(now.wMonth),
        u32::from(now.wDay),
    );
    Some(target - today)
}

fn civil_to_days(y: i32, m: u32, d: u32) -> i64 {
    let y = i64::from(y) - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = i64::from(m) + if m > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// 只引用宿主已经采集的快照。编辑面板无实时源时明确显示空态。
#[derive(Default)]
pub struct Data<'a> {
    pub media: Option<&'a MediaSessionInfo>,
    pub spectrum: [f32; 8],
    pub cpu: f32,
    pub mem: f32,
    pub weather: Option<&'a WeatherSnapshot>,
    pub devices: &'a [WirelessDevice],
}
/// 在组件本地原点绘制，缩放、定位由调用方按共享布局处理。
pub fn draw(
    c: &Canvas,
    cfg: &DesktopWidgets,
    i: usize,
    light: bool,
    data: &Data,
) -> windows::core::Result<()> {
    let [w, h] = cfg.base_size(i);
    let card = &cfg.cards[i];
    let mat = if card.material == "follow" {
        &cfg.material
    } else {
        &card.material
    };
    let surface = Surface {
        material: mat,
        alpha: card.opacity.clamp(10, 100) as f32 / 100.,
    };
    let rect = |left, top, right, bottom| D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    };
    let ink = rgba(if light { [22, 26, 36] } else { [245, 246, 252] }, 1.);
    let accent = rgba(
        if light {
            [40, 89, 182]
        } else {
            [155, 196, 255]
        },
        1.,
    );
    let line = |s: &str, y: f32, size: f32| {
        c.label_left_regular(s, rect(16., y, w - 12., y + 24.), size, ink)
    };
    match i {
        0 => return draw_clock_widget(c, w, h, cfg, light, surface),
        1 => return draw_lyric_widget(c, w, h, cfg, data.media, &data.spectrum, light, surface),
        2 => return draw_system_widget(c, w, h, cfg, data.cpu, data.mem, light, surface),
        3 => return draw_countdown_widget(c, w, h, cfg, light, surface),
        _ => draw_glass_card(c, rect(0., 0., w, h), 22., light, surface)?,
    }
    match i {
        4 => {
            // SAFETY: GetLocalTime 返回本机日期，无外部指针。
            let now = unsafe { GetLocalTime() };
            let (year, month) = (now.wYear as i32, now.wMonth as u32);
            line(&format!("{year} 年 {month} 月"), 10., 15.)?;
            let start = civil_to_days(year, month, 1);
            let end = if month == 12 {
                civil_to_days(year + 1, 1, 1)
            } else {
                civil_to_days(year, month + 1, 1)
            };
            for (j, name) in ["一", "二", "三", "四", "五", "六", "日"]
                .iter()
                .enumerate()
            {
                let x = 14. + j as f32 * 32.;
                c.label_regular(name, rect(x, 38., x + 32., 59.), 11., ink)?;
            }
            for day in 1..=end - start {
                let cell = (start + 3).rem_euclid(7) + day - 1;
                let x = 14. + (cell % 7) as f32 * 32.;
                let y = 61. + (cell / 7) as f32 * 25.;
                let today = day == i64::from(now.wDay);
                if today {
                    c.fill_circle(
                        D2D_POINT_2F {
                            x: x + 16.,
                            y: y + 11.,
                        },
                        11.,
                        accent,
                    )?;
                }
                c.label(
                    &day.to_string(),
                    rect(x, y, x + 32., y + 22.),
                    12.,
                    if today {
                        rgba(if light { [255; 3] } else { [15, 23, 42] }, 1.)
                    } else {
                        ink
                    },
                )?;
            }
        }
        5 => {
            if let Some(a) = data.weather {
                line(&format!("{} · {}", a.city, a.condition), 10., 14.)?;
                c.label_left(
                    &format!("{:.0}°", a.temp_c),
                    rect(14., 36., w - 14., 88.),
                    38.,
                    ink,
                )?;
                line(
                    &format!("体感 {:.0}°   湿度 {}%", a.feels_like_c, a.humidity),
                    94.,
                    13.,
                )?;
            } else {
                line("天气预报", 12., 16.)?;
                line("等待天气服务更新", 60., 13.)?;
            }
        }
        6 => {
            line("外设电量", 9., 15.)?;
            let mut count = 0;
            for (device, battery) in data
                .devices
                .iter()
                .filter(|d| d.online)
                .filter_map(|d| Some((d, d.lowest_battery()?)))
                .take(3)
            {
                let y = 37. + count as f32 * 25.;
                c.label_left_regular(&device.name, rect(16., y, w - 66., y + 24.), 12., ink)?;
                c.label(
                    &format!("{}%", battery.percent),
                    rect(w - 65., y, w - 10., y + 24.),
                    13.,
                    accent,
                )?;
                count += 1;
            }
            if count == 0 {
                line("暂无可用的设备电量", 58., 13.)?
            }
        }
        7 => {
            let left = cfg.todos.iter().filter(|t| !t.done).count();
            line(&format!("今日待办   ·   {left} 项未完成"), 10., 15.)?;
            let mut count = 0;
            for task in cfg
                .todos
                .iter()
                .filter(|t| !card.hide_done || !t.done)
                .take(4)
            {
                line(
                    &format!("{}   {}", if task.done { "✓" } else { "○" }, task.text),
                    42. + count as f32 * 28.,
                    13.,
                )?;
                count += 1;
            }
            if count == 0 {
                line(
                    if cfg.todos.is_empty() {
                        "在编辑面板中添加待办"
                    } else {
                        "已全部完成"
                    },
                    72.,
                    13.,
                )?
            }
        }
        _ => {}
    }
    Ok(())
}
