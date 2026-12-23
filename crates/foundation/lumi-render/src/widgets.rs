//! 桌面和独立编辑面板共享原生绘图，预览不启动第二套数据采集。
use crate::{
    canvas::{Canvas, TextShadow},
    wallpaper::WallpaperViewport,
};
mod material;
mod panels;
use lumi_core::{
    config::DesktopWidgets,
    event::{MediaSessionInfo, WeatherSnapshot, WirelessDevice},
};
pub use material::{draw_surface, draw_surface_with_wallpaper};
use windows::Win32::{
    Foundation::SYSTEMTIME,
    Graphics::Direct2D::{
        Common::{D2D_POINT_2F, D2D_RECT_F, D2D1_COLOR_F},
        D2D1_ROUNDED_RECT,
    },
    System::SystemInformation::GetLocalTime,
};

/// 单张组件在当前帧的交互与壁纸折射状态。
#[derive(Clone, Copy, Debug, Default)]
pub struct WidgetFrameState {
    /// 鼠标悬停弹簧过渡值（`0.0..=1.0`，弹簧过冲时内部自动钳制颜色/透明度插值）。
    pub hover: f32,
    /// 当前卡片在显示器完整屏幕坐标系下的壁纸折射采样视口。
    pub wallpaper: Option<WallpaperViewport>,
}

#[derive(Clone, Copy)]
struct Surface<'a> {
    material: &'a str,
    alpha: f32,
    hover: f32,
    wallpaper: Option<WallpaperViewport>,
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
    material::draw_surface_ex(
        canvas,
        bounds,
        radius,
        light,
        refraction.material,
        refraction.alpha,
        1.0,
        refraction.hover,
        refraction.wallpaper,
    )
}

fn sub_window_surface<'a>(s: Surface<'a>, sub_bounds: D2D_RECT_F) -> Surface<'a> {
    Surface {
        wallpaper: s.wallpaper.map(|vp| WallpaperViewport {
            monitor_size: vp.monitor_size,
            card_origin: [
                vp.card_origin[0] + sub_bounds.left * vp.card_scale,
                vp.card_origin[1] + sub_bounds.top * vp.card_scale,
            ],
            card_scale: vp.card_scale,
        }),
        ..s
    }
}

fn draw_clock_widget(
    canvas: &Canvas,
    width: f32,
    height: f32,
    cfg: &DesktopWidgets,
    light: bool,
    refraction: Surface,
    time: SYSTEMTIME,
) -> windows::core::Result<()> {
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
    let date_str = format!("{}月{}日 {}", time.wMonth, time.wDay, weekday);
    let scale = 1.0;
    let cx = width * 0.5;
    let cy = height * 0.5;
    let ink = panels::material_ink(refraction.material, light);
    let sub_ink = panels::fade(ink, 0.78);

    match cfg.clock_style.as_str() {
        "modern" | "serif" => {
            return panels::clock(canvas, cfg, light, refraction, time, &date_str);
        }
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
            draw_glass_card(
                canvas,
                left_rect,
                22.0 * scale,
                light,
                sub_window_surface(refraction, left_rect),
            )?;
            draw_glass_card(
                canvas,
                right_rect,
                22.0 * scale,
                light,
                sub_window_surface(refraction, right_rect),
            )?;
            canvas.with_font_family(Some("mono_num"), || {
                canvas.label(&format!("{:02}", time.wHour), left_rect, 54.0 * scale, ink)?;
                canvas.label(
                    &format!("{:02}", time.wMinute),
                    right_rect,
                    54.0 * scale,
                    ink,
                )
            })?;
            if cfg.clock_show_seconds {
                canvas.with_font_family(Some("mono_num"), || {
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
                    )
                })?;
            }
            if cfg.clock_show_date {
                let date_rect = D2D_RECT_F {
                    left: cx - 180.0 * scale,
                    top: cy + card_h * 0.5 + 10.0 * scale,
                    right: cx + 180.0 * scale,
                    bottom: cy + card_h * 0.5 + 36.0 * scale,
                };
                canvas.label_regular(&date_str, date_rect, 14.5 * scale, sub_ink)?;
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
            draw_glass_card(
                canvas,
                card,
                28.0 * scale,
                light,
                sub_window_surface(refraction, card),
            )?;
            let time_rect = D2D_RECT_F {
                left: card.left,
                top: card.top + 8.0 * scale,
                right: card.right,
                bottom: card.top + 74.0 * scale,
            };
            canvas.with_font_family(Some("mono_num"), || {
                canvas.label(&time_str, time_rect, 46.0 * scale, ink)
            })?;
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
            draw_glass_card(
                canvas,
                D2D_RECT_F {
                    left: 0.,
                    top: 0.,
                    right: width,
                    bottom: height,
                },
                28.,
                light,
                refraction,
            )?;
            let w = (if cfg.clock_show_seconds { 420.0 } else { 320.0 }) * scale;
            let time_rect = D2D_RECT_F {
                left: cx - w * 0.5,
                top: cy - 52.0 * scale,
                right: cx + w * 0.5,
                bottom: cy + 36.0 * scale,
            };
            canvas.with_font_family(Some("mono_num"), || {
                canvas.label(&time_str, time_rect, 68.0 * scale, ink)
            })?;
            if cfg.clock_show_date {
                let date_rect = D2D_RECT_F {
                    left: cx - 180.0 * scale,
                    top: cy + 38.0 * scale,
                    right: cx + 180.0 * scale,
                    bottom: cy + 68.0 * scale,
                };
                canvas.label_regular(&date_str, date_rect, 15.0 * scale, sub_ink)?;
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
    cfg: &DesktopWidgets,
    media: Option<&MediaSessionInfo>,
    spectrum: &[f32; 8],
    light: bool,
    refraction: Surface,
) -> windows::core::Result<()> {
    let card = D2D_RECT_F {
        left: 0.0,
        top: 0.0,
        right: width,
        bottom: height,
    };
    draw_glass_card(canvas, card, 24.0, light, refraction)?;

    let accent = media.and_then(|m| m.accent_rgb).unwrap_or([56, 189, 248]);
    let disc_center = D2D_POINT_2F {
        x: 42.0,
        y: height * 0.5,
    };
    canvas.fill_circle(disc_center, 25.0, rgba(accent, 0.86))?;
    canvas.fill_circle(disc_center, 7.5, rgba([15, 23, 42], 0.92))?;

    let ink = panels::material_ink(refraction.material, light);
    let sub = panels::fade(ink, 0.72);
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
            left: 80.0,
            top: 16.0,
            right: width - 18.0,
            bottom: 40.0,
        },
        13.5,
        ink,
    )?;
    canvas.label_left_regular(
        artist,
        D2D_RECT_F {
            left: 80.0,
            top: 40.0,
            right: width - 18.0,
            bottom: 60.0,
        },
        11.5,
        sub,
    )?;

    for (i, level) in spectrum.iter().enumerate() {
        let bx = 80.0 + i as f32 * 10.0;
        let bh = (4.0 + level.clamp(0.0, 1.0) * 14.0).min(18.0);
        let bar = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: bx,
                top: height - 13.0 - bh,
                right: bx + 5.0,
                bottom: height - 13.0,
            },
            radiusX: 2.5,
            radiusY: 2.5,
        };
        canvas.solid_round_rect(bar, rgba(accent, 0.88))?;
    }

    if cfg.ambient && refraction.hover > 0.02 {
        panels::draw_material_badge(
            canvas,
            width - 14.0,
            height - 28.0,
            refraction.material,
            light,
            ink,
            true,
            refraction.hover,
        )?;
    }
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

/// 桌面陪伴聊天卡片的轻量只读展示快照（不接触 DPAPI 密文原文，只展示当前人格与公开状态/最近寄语）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CompanionWidgetInfo {
    pub persona: String,
    pub status: String,
    pub message: String,
    pub hint: String,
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
    pub companion: Option<&'a CompanionWidgetInfo>,
}

/// 背景窗只裁剪到卡片内部，翻页时钟中央留空。
pub fn blur_regions(cfg: &DesktopWidgets, i: usize, mut add: impl FnMut(D2D1_ROUNDED_RECT)) {
    let projected = cfg.projected(i);
    let i = cfg.kind(i);
    let cfg = &*projected;
    let [w, h] = cfg.base_size(i);
    let mut shape = |x: f32, y: f32, a: f32, b: f32, r: f32| {
        add(D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: x - a / 2.,
                right: x + a / 2.,
                top: y - b / 2.,
                bottom: y + b / 2.,
            },
            radiusX: r,
            radiusY: r,
        })
    };
    match i {
        0 => match cfg.clock_style.as_str() {
            "flip_card" => {
                for x in [w / 2. - 61., w / 2. + 61.] {
                    shape(x, h / 2., 108., 108., 22.);
                }
            }
            "glass_pill" => shape(
                w / 2.,
                h / 2.,
                if cfg.clock_show_seconds { 310. } else { 246. },
                if cfg.clock_show_date { 112. } else { 86. },
                28.,
            ),
            _ => shape(w / 2., h / 2., w, h, 28.),
        },
        _ => shape(w / 2., h / 2., w, h, if i == 1 { 24. } else { 28. }),
    }
}

/// 默认无悬停/无壁纸视口的绘制入口（兼容离屏单元测试）。
pub fn draw(
    c: &Canvas,
    cfg: &DesktopWidgets,
    i: usize,
    light: bool,
    data: &Data,
) -> windows::core::Result<()> {
    draw_with_state(c, cfg, i, light, data, WidgetFrameState::default())
}

/// 在组件本地原点绘制，支持静默环境态 `saturate(0.76) brightness(0.94)` 连续唤醒、壁纸折射及无界双层柔光文字投影。
pub fn draw_with_state(
    c: &Canvas,
    cfg: &DesktopWidgets,
    i: usize,
    light: bool,
    data: &Data,
    state: WidgetFrameState,
) -> windows::core::Result<()> {
    let projected = cfg.projected(i);
    let i = cfg.kind(i);
    let cfg = &*projected;
    let card = &cfg.cards[i];
    let mat = if card.material == "follow" {
        &cfg.material
    } else {
        &card.material
    };
    let light = if cfg.adaptive_ink {
        state
            .wallpaper
            .and_then(|vp| crate::wallpaper::light_background(vp, cfg.base_size(i)))
            .unwrap_or(light)
    } else {
        light
    };
    let shadow = (mat == "borderless").then(|| {
        if light {
            TextShadow {
                far_y: 2.0,
                near_color: rgba([255, 255, 255], 0.90),
                near_y: 1.0,
            }
        } else {
            TextShadow {
                far_y: 2.6,
                near_color: rgba([0, 0, 0], 0.58),
                near_y: 1.0,
            }
        }
    });
    let amb = if cfg.ambient {
        1.0 - state.hover.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let sat = 1.0 - 0.24 * amb;
    let bri = 1.0 - 0.06 * amb;
    c.with_color_filter(sat, bri, || {
        c.with_text_shadow(shadow, || draw_card(c, cfg, i, light, data, mat, state))
    })
}

fn draw_card(
    c: &Canvas,
    cfg: &DesktopWidgets,
    i: usize,
    light: bool,
    data: &Data,
    mat: &str,
    state: WidgetFrameState,
) -> windows::core::Result<()> {
    let [w, h] = cfg.base_size(i);
    let card = &cfg.cards[i];
    let surface = Surface {
        material: mat,
        alpha: card
            .opacity
            .clamp(if cfg.adaptive_ink { 68 } else { 10 }, 100) as f32
            / 100.,
        hover: state.hover,
        wallpaper: state.wallpaper,
    };
    let rect = |left, top, right, bottom| D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    };
    let ink = panels::material_ink(mat, light);
    let muted = panels::fade(ink, 0.75);
    let accent = rgba(
        if light {
            [14, 116, 144]
        } else {
            [56, 189, 248]
        },
        1.0,
    );

    match i {
        // 每帧一次性读取日期和时间，跨日或唤醒时不依赖上次绘制的时间。
        0 => return draw_clock_widget(c, w, h, cfg, light, surface, unsafe { GetLocalTime() }),
        1 => return draw_lyric_widget(c, w, h, cfg, data.media, &data.spectrum, light, surface),
        2 | 3 | 5 | 6 => return panels::draw(c, cfg, i, light, surface, data),
        _ => draw_glass_card(c, rect(0., 0., w, h), 28., light, surface)?,
    }

    match i {
        4 => {
            // SAFETY: GetLocalTime 返回本机日期，无外部指针。
            let now = unsafe { GetLocalTime() };
            let (year, month) = (now.wYear as i32, now.wMonth as u32);
            c.label_left(
                &format!("{year} 年 {month} 月"),
                rect(20., 16., w - 98., 38.),
                13.5,
                ink,
            )?;
            panels::draw_material_badge(
                c,
                w - 18.,
                17.,
                mat,
                light,
                ink,
                cfg.ambient,
                state.hover,
            )?;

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
                let x = 18. + j as f32 * 32.5;
                c.label_regular(name, rect(x, 42., x + 32.5, 62.), 11., muted)?;
            }
            c.with_font_family(Some("mono_num"), || {
                for day in 1..=end - start {
                    let cell = (start + 3).rem_euclid(7) + day - 1;
                    let x = 18. + (cell % 7) as f32 * 32.5;
                    let y = 65. + (cell / 7) as f32 * 25.;
                    let today = day == i64::from(now.wDay);
                    if today {
                        c.fill_circle(
                            D2D_POINT_2F {
                                x: x + 16.25,
                                y: y + 11.,
                            },
                            11.,
                            accent,
                        )?;
                    }
                    c.label(
                        &day.to_string(),
                        rect(x, y, x + 32.5, y + 22.),
                        12.,
                        if today {
                            rgba(if light { [255; 3] } else { [15, 23, 42] }, 1.)
                        } else {
                            ink
                        },
                    )?;
                }
                Ok(())
            })?;
        }
        7 => {
            let left = cfg.todos.iter().filter(|t| !t.done).count();
            c.label_left(
                &format!("今日待办 · {left} 项"),
                rect(20., 16., w - 98., 38.),
                13.,
                ink,
            )?;
            panels::draw_material_badge(
                c,
                w - 18.,
                17.,
                mat,
                light,
                ink,
                cfg.ambient,
                state.hover,
            )?;

            let mut count = 0;
            for task in cfg
                .todos
                .iter()
                .filter(|t| !card.hide_done || !t.done)
                .take(4)
            {
                let y = 46. + count as f32 * 29.;
                panels::draw_sub_surface(c, rect(18., y, w - 18., y + 24.), 8., mat, light, 0.75)?;
                c.label_left_regular(
                    &format!("{}  {}", if task.done { "✓" } else { "○" }, task.text),
                    rect(26., y, w - 24., y + 24.),
                    12.,
                    if task.done { muted } else { ink },
                )?;
                count += 1;
            }
            if count == 0 {
                c.label_left_regular(
                    if cfg.todos.is_empty() {
                        "在编辑面板中添加待办"
                    } else {
                        "今日事项已全部完成"
                    },
                    rect(20., 80., w - 20., 108.),
                    12.5,
                    muted,
                )?;
            }
        }
        8 => {
            let persona = data
                .companion
                .map(|c| c.persona.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("微光");
            let status = data
                .companion
                .map(|c| c.status.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("随时在呢");
            let message = data
                .companion
                .map(|c| c.message.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("随时都在，想聊什么都可以找我。");
            let hint = data
                .companion
                .map(|c| c.hint.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("在灵动岛或设置中心随时继续对话");

            // 左上角 Lumi 标志性三点机器人小头像
            c.fill_circle(D2D_POINT_2F { x: 24., y: 24. }, 2.3, ink)?;
            c.fill_circle(D2D_POINT_2F { x: 33., y: 24. }, 2.3, ink)?;
            c.solid_round_rect(
                D2D1_ROUNDED_RECT {
                    rect: rect(25.5, 29.0, 31.5, 31.6),
                    radiusX: 1.3,
                    radiusY: 1.3,
                },
                accent,
            )?;

            // 顶部人格名 + 右上角状态胶囊
            c.label_left(persona, rect(42., 16., w - 88., 38.), 14., ink)?;
            let pill = rect(w - 86., 17., w - 18., 37.);
            panels::draw_sub_surface(c, pill, 10., mat, light, 1.0)?;
            c.label_regular(status, pill, 10.5, accent)?;

            // 中部陪伴消息（最多两行展示，超长按字符截断）
            let chars: Vec<char> = message.chars().collect();
            let line1_end = chars.len().min(17);
            let line1: String = chars[..line1_end].iter().collect();
            let line2: String = if chars.len() > line1_end {
                let mut tail: String = chars[line1_end..chars.len().min(line1_end + 16)]
                    .iter()
                    .collect();
                if chars.len() > line1_end + 16 {
                    tail.push('…');
                }
                tail
            } else {
                String::new()
            };
            let body_ink = panels::fade(ink, 0.92);
            c.label_left_regular(&line1, rect(20., 48., w - 20., 70.), 12.5, body_ink)?;
            if !line2.is_empty() {
                c.label_left_regular(&line2, rect(20., 70., w - 20., 92.), 12.5, body_ink)?;
            }

            // 底部 10% 细分割线与引导提示
            c.stroke_line(
                D2D_POINT_2F { x: 20., y: h - 36. },
                D2D_POINT_2F {
                    x: w - 20.,
                    y: h - 36.,
                },
                1.0,
                panels::fade(ink, 0.10),
            )?;
            c.label_left_regular(hint, rect(20., h - 31., w - 20., h - 10.), 11., muted)?;
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod clock_tests {
    use super::*;
    use crate::offscreen::OffscreenSurface;

    #[test]
    #[ignore = "需要 Direct3D 离屏绘制"]
    fn native_materials_render_all_cards() {
        let surface = OffscreenSurface::new(492, 270).unwrap();
        let mut pixels = vec![0; 492 * 270 * 4];
        let data = Data {
            cpu: 38.,
            mem: 64.,
            ..Default::default()
        };
        for light in [false, true] {
            let mut samples = Vec::new();
            for key in ["glass", "mica", "metal", "paper", "borderless"] {
                let cfg = DesktopWidgets {
                    material: key.into(),
                    ..Default::default()
                };
                for i in 0..lumi_core::desktop_layout::COUNT {
                    let [w, h] = cfg.base_size(i);
                    assert!(w <= 492. && h <= 270.);
                    surface
                        .draw_rgba(96, &mut pixels, |c| draw(c, &cfg, i, light, &data))
                        .unwrap();
                    assert!(pixels.chunks_exact(4).any(|p| p[3] != 0), "{i}: {key}");
                    if i == 2 {
                        // 取顶栏与仪表之间的卡片底面采样点 (x=240, y=44)
                        let at = (492 * 44 + 240) * 4;
                        samples.push(pixels[at..at + 4].to_vec());
                        assert_eq!(pixels[at + 3] == 0, key == "borderless");
                    }
                }
            }
            samples.sort();
            samples.dedup();
            assert_eq!(samples.len(), 5);
        }
    }

    #[test]
    #[ignore = "需要 Direct3D 离屏绘制"]
    fn ambient_state_desaturates_hides_badge_and_recovers_on_hover() {
        let surface = OffscreenSurface::new(492, 270).unwrap();
        let data = Data {
            cpu: 45.,
            mem: 62.,
            ..Default::default()
        };
        let cfg = DesktopWidgets {
            material: "paper".into(),
            ambient: true,
            ..Default::default()
        };
        let mut resting = vec![0; 492 * 270 * 4];
        let mut hovered = vec![0; 492 * 270 * 4];
        surface
            .draw_rgba(96, &mut resting, |c| {
                draw_with_state(
                    c,
                    &cfg,
                    2,
                    false,
                    &data,
                    WidgetFrameState {
                        hover: 0.0,
                        wallpaper: None,
                    },
                )
            })
            .unwrap();
        surface
            .draw_rgba(96, &mut hovered, |c| {
                draw_with_state(
                    c,
                    &cfg,
                    2,
                    false,
                    &data,
                    WidgetFrameState {
                        hover: 1.0,
                        wallpaper: None,
                    },
                )
            })
            .unwrap();
        assert_ne!(resting, hovered);
    }

    #[test]
    #[ignore = "需要 Direct3D 离屏绘制"]
    fn clock_rollover_and_resume_clear_previous_pixels() {
        let surface = OffscreenSurface::new(424, 254).unwrap();
        let before = SYSTEMTIME {
            wYear: 2026,
            wMonth: 12,
            wDay: 31,
            wDayOfWeek: 4,
            wHour: 23,
            wMinute: 59,
            wSecond: 59,
            ..Default::default()
        };
        let midnight = SYSTEMTIME {
            wYear: 2027,
            wMonth: 1,
            wDay: 1,
            wDayOfWeek: 5,
            ..Default::default()
        };
        for style in ["minimal_typo", "flip_card", "glass_pill", "modern", "serif"] {
            for light in [false, true] {
                for seconds in [false, true] {
                    let cfg = DesktopWidgets {
                        clock_style: style.into(),
                        clock_show_seconds: seconds,
                        clock_show_date: true,
                        ..Default::default()
                    };
                    let [w, h] = cfg.base_size(0);
                    let render = |time| {
                        let mut pixels = vec![0; 424 * 254 * 4];
                        surface
                            .draw_rgba(96, &mut pixels, |canvas| {
                                let skin = Surface {
                                    material: &cfg.material,
                                    alpha: 1.0,
                                    hover: 0.0,
                                    wallpaper: None,
                                };
                                draw_clock_widget(canvas, w, h, &cfg, light, skin, time)
                            })
                            .unwrap();
                        assert!(pixels.chunks_exact(4).any(|p| p[3] > 0));
                        pixels
                    };
                    let initial = render(before);
                    let next = render(midnight);
                    assert!(initial != next);
                    assert!(
                        next != render(SYSTEMTIME {
                            wDay: 2,
                            wDayOfWeek: 6,
                            ..midnight
                        })
                    );
                    assert_eq!(
                        seconds,
                        next != render(SYSTEMTIME {
                            wSecond: 1,
                            ..midnight
                        })
                    );
                    assert!(
                        next != render(SYSTEMTIME {
                            wHour: 8,
                            ..midnight
                        })
                    );
                    assert!(initial == render(before));
                }
            }
        }
    }
}
