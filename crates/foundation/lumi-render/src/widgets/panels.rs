//! 原型五张核心信息卡的 1:1 Direct2D 渲染器，桌面运行态与独立编辑器共用同一套绘图与快照。

use std::sync::OnceLock;

use super::*;
use windows::{
    Win32::{
        Foundation::ERROR_SUCCESS,
        Graphics::Direct2D::{Common::D2D1_GRADIENT_STOP, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES},
        System::{
            Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW},
            SystemInformation::{GetSystemInfo, GlobalMemoryStatusEx, MEMORYSTATUSEX, SYSTEM_INFO},
        },
    },
    core::{Result, w},
};

fn rect(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}

fn point(x: f32, y: f32) -> D2D_POINT_2F {
    D2D_POINT_2F { x, y }
}

fn rounded(rect: D2D_RECT_F, r: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect,
        radiusX: r,
        radiusY: r,
    }
}

pub(super) fn fade(mut c: D2D1_COLOR_F, a: f32) -> D2D1_COLOR_F {
    c.a *= a;
    c
}

/// 严格复原原型五套材质在明暗主题下的正文主墨色。
pub(super) fn material_ink(material: &str, light: bool) -> D2D1_COLOR_F {
    rgba(
        match (material, light) {
            ("paper", true) => [36, 35, 32],      // #242320
            ("paper", false) => [230, 226, 216],  // #e6e2d8
            ("metal", false) => [226, 232, 240],  // #e2e8f0
            ("metal", true) => [30, 41, 59],      // #1e293b
            ("mica", false) => [241, 245, 249],   // #f1f5f9
            ("borderless", false) => [255, 255, 255],
            (_, true) => [15, 23, 42],            // #0f172a
            _ => [248, 250, 252],                 // #f8fafc
        },
        1.0,
    )
}

pub(super) fn material_name(material: &str) -> Option<&'static str> {
    match material {
        "glass" | "liquid" => Some("流体毛玻璃"),
        "mica" => Some("哑光云母"),
        "metal" => Some("阳极氧化金属"),
        "paper" => Some("墨水屏/暖纸"),
        "borderless" => Some("无界悬浮"),
        _ => None,
    }
}

/// 1:1 复原原型 `.sub-surface` 次级质感（含阳极金属 CNC 内凹阴影+底唇高光、无界半透无描边）。
pub(super) fn draw_sub_surface(
    c: &Canvas,
    b: D2D_RECT_F,
    radius: f32,
    material: &str,
    light: bool,
    alpha_scale: f32,
) -> Result<()> {
    let a = alpha_scale.clamp(0.0, 1.0);
    if a <= 0.005 {
        return Ok(());
    }
    let rr = rounded(b, radius);
    match (material, light) {
        ("metal", false) => {
            // background: rgba(0, 0, 0, 0.28);
            // box-shadow: inset 0 2px 4px rgba(0, 0, 0, 0.55), 0 1px 0 rgba(255, 255, 255, 0.08);
            // border: 1px solid rgba(0, 0, 0, 0.35);
            let lip = rounded(rect(b.left, b.top + 1.0, b.right, b.bottom + 1.0), radius);
            c.stroke_round_rect(lip, rgba([255, 255, 255], 0.08 * a), 1.0)?;
            c.solid_round_rect(rr, rgba([0, 0, 0], 0.28 * a))?;
            let h = (b.bottom - b.top).max(10.0);
            let top_band = (5.0 / h).clamp(0.06, 0.40);
            c.linear_round_rect(
                rr,
                D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: point((b.left + b.right) * 0.5, b.top),
                    endPoint: point((b.left + b.right) * 0.5, b.bottom),
                },
                &[
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: rgba([0, 0, 0], 0.52 * a),
                    },
                    D2D1_GRADIENT_STOP {
                        position: top_band,
                        color: rgba([0, 0, 0], 0.0),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: rgba([0, 0, 0], 0.0),
                    },
                ],
            )?;
            c.stroke_round_rect(rr, rgba([0, 0, 0], 0.35 * a), 1.0)
        }
        ("metal", true) => {
            // background: rgba(255, 255, 255, 0.42);
            // box-shadow: inset 0 2px 4px rgba(15, 23, 42, 0.14), 0 1px 0 rgba(255, 255, 255, 0.8);
            // border: 1px solid rgba(15, 23, 42, 0.12);
            let lip = rounded(rect(b.left, b.top + 1.0, b.right, b.bottom + 1.0), radius);
            c.stroke_round_rect(lip, rgba([255, 255, 255], 0.80 * a), 1.0)?;
            c.solid_round_rect(rr, rgba([255, 255, 255], 0.42 * a))?;
            let h = (b.bottom - b.top).max(10.0);
            let top_band = (5.0 / h).clamp(0.06, 0.40);
            c.linear_round_rect(
                rr,
                D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: point((b.left + b.right) * 0.5, b.top),
                    endPoint: point((b.left + b.right) * 0.5, b.bottom),
                },
                &[
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: rgba([15, 23, 42], 0.14 * a),
                    },
                    D2D1_GRADIENT_STOP {
                        position: top_band,
                        color: rgba([15, 23, 42], 0.0),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: rgba([15, 23, 42], 0.0),
                    },
                ],
            )?;
            c.stroke_round_rect(rr, rgba([15, 23, 42], 0.12 * a), 1.0)
        }
        ("borderless", _) => {
            // background: rgba(128, 128, 128, 0.12); border-color: transparent;
            c.solid_round_rect(rr, rgba([128, 128, 128], 0.13 * a))
        }
        (_, true) => {
            c.solid_round_rect(rr, rgba([15, 23, 42], 0.05 * a))?;
            c.stroke_round_rect(rr, rgba([15, 23, 42], 0.06 * a), 1.0)
        }
        _ => {
            c.solid_round_rect(rr, rgba([255, 255, 255], 0.08 * a))?;
            c.stroke_round_rect(rr, rgba([255, 255, 255], 0.08 * a), 1.0)
        }
    }
}

/// 绘制右上角材质徽标（静默环境态下 `opacity: 0 -> 1` 且 `translateY(4px -> 0)` 平滑上浮）。
pub(super) fn draw_material_badge(
    c: &Canvas,
    right_edge: f32,
    top_y: f32,
    material: &str,
    light: bool,
    ink: D2D1_COLOR_F,
    ambient: bool,
    hover: f32,
) -> Result<()> {
    let Some(name) = material_name(material) else {
        return Ok(());
    };
    let progress = if ambient {
        hover.clamp(0.0, 1.0)
    } else {
        1.0
    };
    if progress <= 0.01 {
        return Ok(());
    }
    let dy = if ambient {
        4.0 * (1.0 - progress)
    } else {
        0.0
    };
    let text_w = c.label_width_semibold(name, 10.0).unwrap_or(52.0);
    let pill_w = (text_w + 16.0).max(62.0);
    let pill = rect(right_edge - pill_w, top_y + dy, right_edge, top_y + 20.0 + dy);
    draw_sub_surface(c, pill, 7.5, material, light, progress)?;
    c.label(name, pill, 10.0, fade(ink, 0.90 * progress))
}

struct Panel<'a, 'b> {
    c: &'a Canvas<'b>,
    w: f32,
    h: f32,
    light: bool,
    surface: Surface<'a>,
    ink: D2D1_COLOR_F,
    muted: D2D1_COLOR_F,
}

impl<'a, 'b> Panel<'a, 'b> {
    #[allow(clippy::too_many_arguments)]
    fn new(
        c: &'a Canvas<'b>,
        size: [f32; 2],
        light: bool,
        s: Surface<'a>,
        title: &str,
        subtitle_mono: Option<&str>,
        with_divider: bool,
        ambient: bool,
    ) -> Result<Self> {
        let [w, h] = size;
        draw_glass_card(c, rect(0., 0., w, h), 28., light, s)?;
        let ink = material_ink(s.material, light);
        let muted = fade(ink, 0.75);

        // 左上角 `.led-dot` 指示灯（金属模式专属荧光绿光晕 + 白芯高光）
        let dot = point(25.5, 28.0);
        if s.material == "metal" {
            c.radial_ellipse(
                dot,
                8.5,
                8.5,
                rgba([52, 211, 153], 0.62),
                rgba([52, 211, 153], 0.0),
            )?;
            c.fill_circle(dot, 3.5, rgba([52, 211, 153], 1.0))?;
            c.fill_circle(dot, 1.25, rgba([255, 255, 255], 0.92))?;
        } else {
            c.fill_circle(dot, 3.5, rgba([16, 185, 129], 0.95))?;
        }

        c.label_left(title, rect(37., 18., w - 102., 38.), 12., muted)?;
        if let Some(sub) = subtitle_mono.filter(|v| !v.is_empty()) {
            let title_w = c.label_width_semibold(title, 12.).unwrap_or(76.);
            let sub_x = 37. + title_w + 8.;
            if sub_x < w - 114. {
                c.with_font_family(Some("mono_num"), || {
                    c.label_left_regular(sub, rect(sub_x, 18., w - 104., 38.), 11.5, fade(ink, 0.48))
                })?;
            }
        }

        draw_material_badge(c, w - 22., 18., s.material, light, ink, ambient, s.hover)?;

        // 底部分割线：`border-t border-current/10`（10% 细腻分割线）
        if with_divider {
            c.stroke_line(
                point(22., h - 41.),
                point(w - 22., h - 41.),
                1.,
                fade(ink, 0.10),
            )?;
        }

        Ok(Self {
            c,
            w,
            h,
            light,
            surface: s,
            ink,
            muted,
        })
    }

    fn sub_box(&self, b: D2D_RECT_F, radius: f32) -> Result<()> {
        draw_sub_surface(self.c, b, radius, self.surface.material, self.light, 1.0)
    }

    fn footer(&self, left: &str, right: &str, mono: bool) -> Result<()> {
        let draw_fn = || -> Result<()> {
            let right_w = if right.is_empty() {
                0.0
            } else {
                self.c.label_width(right, 11.0)? + 8.0
            };
            let split = (self.w - 22.0 - right_w).max(90.0);
            self.c.label_left_regular(
                left,
                rect(22., self.h - 38., split, self.h - 10.),
                11.,
                fade(self.ink, 0.72),
            )?;
            if !right.is_empty() {
                self.c.label_right(
                    right,
                    rect(split, self.h - 38., self.w - 22., self.h - 10.),
                    11.,
                    fade(self.ink, 0.72),
                )?;
            }
            Ok(())
        };
        if mono {
            self.c.with_font_family(Some("mono_num"), draw_fn)
        } else {
            draw_fn()
        }
    }

    fn gauge(&self, i: usize, name: &str, value: f32, color: [u8; 3]) -> Result<()> {
        // 4 个面板总宽 492 - 44 = 448；单宽 104.5，间距 10 -> 104.5*4 + 30 = 448
        let card_w = 104.5;
        let gap = 10.0;
        let left = 22.0 + i as f32 * (card_w + gap);
        let right = left + card_w;
        let cx = (left + right) * 0.5;
        let cy = 94.0;
        let ring_r = 25.0;

        self.sub_box(rect(left, 50., right, 160.), 16.)?;
        self.c
            .stroke_circle(point(cx, cy), ring_r, 5.5, fade(self.ink, 0.14))?;
        if value.is_finite() && value > 0.0 {
            let pct = value.clamp(0.0, 100.0);
            let arc = pct * std::f32::consts::TAU / 100.0;
            let points: [_; 65] = std::array::from_fn(|j| {
                let angle = arc * j as f32 / 64.0;
                (cx + ring_r * angle.sin(), cy - ring_r * angle.cos())
            });
            self.c.stroke_polyline(&points, 5.5, rgba(color, 1.0))?;
        }
        let text = if value.is_finite() {
            format!("{value:.0}%")
        } else {
            "—".into()
        };
        self.c.with_font_family(Some("mono_num"), || {
            self.c
                .label(&text, rect(cx - 42., cy - 14., cx + 42., cy + 14.), 13.5, self.ink)
        })?;
        self.c.label_regular(
            name,
            rect(left + 4., 131., right - 4., 154.),
            11.,
            fade(self.ink, 0.72),
        )
    }
}

pub(super) fn clock(
    c: &Canvas,
    cfg: &DesktopWidgets,
    light: bool,
    s: Surface,
    t: SYSTEMTIME,
    date: &str,
) -> Result<()> {
    let serif = cfg.clock_style == "serif";
    let p = Panel::new(
        c,
        cfg.base_size(0),
        light,
        s,
        if serif {
            "艺术时钟 · 衬线"
        } else {
            "艺术时钟 · 现代"
        },
        None,
        cfg.clock_show_date,
        cfg.ambient,
    )?;

    c.with_font_family(
        Some(if serif { "serif_clock" } else { "mono_num" }),
        || {
            c.label_left(
                &format!("{:02}:{:02}", t.wHour, t.wMinute),
                rect(21., 50., p.w - 20., 124.),
                60.,
                p.ink,
            )
        },
    )?;

    // 第二行：秒数 (mono, opacity 0.65) · 日期星期 (medium, opacity 0.90)
    let mut cur_x = 22.0;
    if cfg.clock_show_seconds {
        let sec = format!("{:02}", t.wSecond);
        let sw = c.with_font_family(Some("mono_num"), || {
            c.label_left_regular(&sec, rect(cur_x, 127., cur_x + 40., 151.), 14., fade(p.ink, 0.65))?;
            c.label_width(&sec, 14.)
        })?;
        cur_x += sw + 7.0;
        if cfg.clock_show_date {
            c.label_left_regular("·", rect(cur_x, 127., cur_x + 14., 151.), 13., fade(p.ink, 0.55))?;
            cur_x += 13.0;
        }
    }
    if cfg.clock_show_date {
        c.label_left(
            date,
            rect(cur_x, 127., p.w - 22., 151.),
            14.,
            fade(p.ink, 0.90),
        )?;

        // 底栏：左侧农历与节气，右侧 `.sub-surface` 节日倒计时胶囊
        let year = i32::from(t.wYear);
        let month = u32::from(t.wMonth);
        let day = u32::from(t.wDay);
        let lunar = lunar_footer_text(year, month, day);
        let (badge_text, pill_w) = {
            let text = upcoming_festival_badge(year, month, day);
            let tw = c.label_width(&text, 11.0).unwrap_or(68.0);
            (text, (tw + 16.0).max(74.0))
        };
        c.label_left_regular(
            &lunar,
            rect(22., p.h - 37., p.w - 28. - pill_w, p.h - 11.),
            11.5,
            fade(p.ink, 0.75),
        )?;
        let pill = rect(p.w - 22. - pill_w, p.h - 35., p.w - 22., p.h - 13.);
        p.sub_box(pill, 6.5)?;
        c.label_regular(&badge_text, pill, 11.0, fade(p.ink, 0.86))?;
    }
    Ok(())
}

pub(super) fn draw(
    c: &Canvas,
    cfg: &DesktopWidgets,
    i: usize,
    light: bool,
    s: Surface,
    data: &Data,
) -> Result<()> {
    match i {
        // 组件 2：系统硬件监控
        2 => {
            let cpu_tag = short_cpu_label();
            let p = Panel::new(
                c,
                cfg.base_size(2),
                light,
                s,
                "系统硬件监控",
                (!cpu_tag.is_empty()).then_some(cpu_tag),
                true,
                cfg.ambient,
            )?;
            // 采集器没有 GPU 与温度时保留仪表位置并显示破折号，绝不伪造传感器数值。
            for (j, (name, v, rgb)) in [
                ("CPU", data.cpu, [56, 189, 248]),
                ("GPU", f32::NAN, [167, 139, 250]),
                ("内存", data.mem, [52, 211, 153]),
                ("核心温度", f32::NAN, [251, 146, 60]),
            ]
            .into_iter()
            .enumerate()
            {
                p.gauge(j, name, v, rgb)?;
            }
            let (left_meta, right_meta) = hardware_footer_meta(data.cpu, data.mem);
            p.footer(&left_meta, &right_meta, true)
        }
        // 组件 3：倒计时与便签（原型无多余底部分割线，底部即为 `.sub-surface` 本周备忘面板）
        3 => {
            let p = Panel::new(
                c,
                cfg.base_size(3),
                light,
                s,
                "倒计时与便签",
                None,
                false,
                cfg.ambient,
            )?;
            let w = p.w;
            let raw_title = cfg.countdown_title.trim();
            let title = if raw_title.is_empty() {
                "专注当下"
            } else {
                raw_title
            };
            if let Some(days) = days_until(&cfg.countdown_target_date) {
                let prefix = if days < 0 {
                    format!("已过 · {title}")
                } else if days == 0 {
                    format!("今天 · {title}")
                } else {
                    format!("距离 · {title}")
                };
                c.label_left_regular(&prefix, rect(22., 46., w - 22., 66.), 12., fade(p.ink, 0.70))?;
                let n = days.abs().to_string();
                let size = if n.len() > 5 { 36. } else { 48. };
                let num_w = c.with_font_family(Some("mono_num"), || {
                    c.label_left_bold(&n, rect(21., 65., w - 60., 122.), size, p.ink)?;
                    c.label_width_bold(&n, size)
                })?;
                let unit = if days < 0 {
                    "天前"
                } else if days == 0 {
                    "天 · 今日"
                } else {
                    "天"
                };
                c.label_left(
                    unit,
                    rect((28. + num_w).min(w - 68.), 88., w - 18., 118.),
                    14.,
                    fade(p.ink, 0.75),
                )?;
            } else {
                c.label_left_regular(title, rect(22., 48., w - 22., 68.), 12., fade(p.ink, 0.70))?;
                c.label_left(
                    "保持热爱，奔赴山海",
                    rect(22., 72., w - 22., 114.),
                    20.,
                    p.ink,
                )?;
            }

            let memo = rect(22., 124., w - 22., p.h - 18.);
            p.sub_box(memo, 12.)?;
            c.label_left(
                "📌 本周备忘",
                rect(32., 130., w - 32., 150.),
                11.5,
                fade(p.ink, 0.90),
            )?;
            let mut count = 0;
            if cfg.todo_enabled {
                for task in cfg.todos.iter().filter(|t| !t.done).take(2) {
                    let y = 152. + count as f32 * 19.;
                    c.label_left_regular(
                        &format!("• {}", task.text),
                        rect(32., y, w - 32., y + 18.),
                        11.5,
                        fade(p.ink, 0.78),
                    )?;
                    count += 1;
                }
            }
            if count == 0 {
                let fallback = if cfg.todo_enabled {
                    "• 暂无未完成待办事项"
                } else if !cfg.countdown_target_date.trim().is_empty() {
                    "• 开启「待办事项」后联动显示备忘"
                } else {
                    "• 双击卡片设置目标日期与待办备忘"
                };
                c.label_left_regular(
                    fallback,
                    rect(32., 155., w - 32., 178.),
                    11.5,
                    fade(p.ink, 0.72),
                )?;
            }
            Ok(())
        }
        // 组件 5：天气与环境状态
        5 => {
            let header = match data.weather {
                Some(a) if !a.city.trim().is_empty() => format!("环境 · {}", a.city.trim()),
                _ => "环境与日落".into(),
            };
            let p = Panel::new(
                c,
                cfg.base_size(5),
                light,
                s,
                &header,
                None,
                true,
                cfg.ambient,
            )?;
            let w = p.w;
            let Some(a) = data.weather else {
                draw_weather_illustration(c, w - 58., 98., 1, "多云", false, light, p.ink)?;
                c.label_left("--°", rect(21., 54., w - 104., 114.), 46., fade(p.ink, 0.55))?;
                c.label_left_regular(
                    "等待天气服务同步",
                    rect(22., 118., w - 100., 142.),
                    12.5,
                    p.muted,
                )?;
                return p.footer("日出 —", "日落 —", true);
            };

            c.with_font_family(Some("mono_num"), || {
                c.label_left(
                    &format!("{:.0}°", a.temp_c),
                    rect(21., 52., w - 98., 116.),
                    50.,
                    p.ink,
                )
            })?;
            c.label_left_regular(
                &format!("{} · 风速 {:.0} km/h", a.condition, a.wind_speed_kmh),
                rect(22., 118., w - 96., 140.),
                12.,
                fade(p.ink, 0.78),
            )?;
            c.label_left_regular(
                &format!("体感 {:.0}° · 湿度 {}%", a.feels_like_c, a.humidity),
                rect(22., 140., w - 96., 160.),
                11.,
                fade(p.ink, 0.62),
            )?;

            draw_weather_illustration(
                c,
                w - 56.,
                98.,
                a.code,
                &a.condition,
                a.is_night,
                light,
                p.ink,
            )?;

            // 底栏左侧：原型同款橙粉横向渐变描边胶囊 + 右侧等宽日落时间
            let sunrise_text = format!(
                "🌅 日出 {}",
                if a.sunrise.is_empty() { "—" } else { &a.sunrise }
            );
            let pill_w = (c.label_width(&sunrise_text, 11.0).unwrap_or(88.0) + 20.0).clamp(96.0, 146.0);
            let pill = rect(22., p.h - 35., 22. + pill_w, p.h - 12.);
            let pill_rr = rounded(pill, 11.5);
            c.linear_round_rect(
                pill_rr,
                D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: point(pill.left, pill.top),
                    endPoint: point(pill.right, pill.top),
                },
                &[
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: rgba([249, 115, 22], 0.26),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: rgba([236, 72, 153], 0.26),
                    },
                ],
            )?;
            c.stroke_round_rect(pill_rr, rgba([251, 146, 60], 0.34), 1.0)?;
            c.label(&sunrise_text, pill, 10.8, fade(p.ink, 0.92))?;

            let sunset_text = format!(
                "日落 {}",
                if a.sunset.is_empty() { "—" } else { &a.sunset }
            );
            c.with_font_family(Some("mono_num"), || {
                c.label_right(
                    &sunset_text,
                    rect(26. + pill_w, p.h - 36., w - 22., p.h - 11.),
                    11.,
                    fade(p.ink, 0.72),
                )
            })
        }
        // 组件 6：外设电量
        _ => {
            let p = Panel::new(
                c,
                cfg.base_size(6),
                light,
                s,
                "外设电量",
                None,
                true,
                cfg.ambient,
            )?;
            let w = p.w;
            let mut count = 0;
            let mut low_device: Option<&str> = None;
            for (device, battery) in data
                .devices
                .iter()
                .filter(|d| d.online)
                .filter_map(|d| Some((d, d.lowest_battery()?)))
                .take(3)
            {
                let y = 49. + count as f32 * 39.;
                let v = battery.percent.min(100);
                let color = rgba(
                    match (v, light) {
                        (0..=25, true) => [217, 119, 6],   // amber-600
                        (0..=25, false) => [251, 191, 36], // amber-400
                        (26..=70, _) => [56, 189, 248],    // sky-400
                        _ => [52, 211, 153],               // emerald-400
                    },
                    1.0,
                );
                use lumi_core::event::DeviceKind;
                let glyph = match device.kind {
                    DeviceKind::Mouse => "🖱",
                    DeviceKind::Keyboard => "⌨",
                    DeviceKind::Controller => "🎮",
                    DeviceKind::Headset | DeviceKind::Earbuds => "🎧",
                    DeviceKind::Unknown => "📱",
                };
                c.label_left(
                    &format!("{glyph} {}", device.name),
                    rect(22., y, w - 74., y + 20.),
                    12.,
                    p.ink,
                )?;
                c.with_font_family(Some("mono_num"), || {
                    c.label_right(
                        &format!("{v}%"),
                        rect(w - 72., y, w - 22., y + 20.),
                        11.5,
                        if v <= 25 { color } else { fade(p.ink, 0.85) },
                    )
                })?;

                let track = rect(22., y + 23., w - 22., y + 30.5);
                c.solid_round_rect(rounded(track, 3.75), fade(p.ink, 0.15))?;
                if v > 0 {
                    let fill_w = ((w - 44.) * f32::from(v) / 100.).max(7.5);
                    let fill = rect(22., y + 23., (22. + fill_w).min(w - 22.), y + 30.5);
                    c.solid_round_rect(rounded(fill, 3.75), color)?;
                }
                if v <= 25 && battery.charging != Some(true) && low_device.is_none() {
                    low_device = Some(device.name.as_str());
                }
                count += 1;
            }
            if count == 0 {
                c.label_left_regular(
                    "暂无在线外设电量",
                    rect(22., 88., w - 22., 128.),
                    13.5,
                    p.muted,
                )?;
            }
            let online_total = data.devices.iter().filter(|d| d.online).count();
            let right_hint = match low_device {
                Some(_) => "低电量建议充电",
                None => "",
            };
            p.footer(&format!("{online_total} 台设备已连接"), right_hint, false)
        }
    }
}

/// 1:1 复原 HTML 原型 SVG 的分层天气矢量插画（渐变太阳 `#fde047 -> #f97316` + 半透明饱满云朵 + 雨雪晴夜变体）。
#[allow(clippy::too_many_arguments)]
fn draw_weather_illustration(
    c: &Canvas,
    cx: f32,
    cy: f32,
    code: u16,
    condition: &str,
    is_night: bool,
    light: bool,
    ink: D2D1_COLOR_F,
) -> Result<()> {
    let is_snow = condition.contains('雪') || matches!(code, 71..=77 | 85 | 86);
    let is_rain = !is_snow
        && (condition.contains('雨') || condition.contains('雷') || matches!(code, 51..=67 | 80..=82 | 95..=99));
    let is_clear = !is_snow && !is_rain && (code == 0 || condition == "晴");

    let draw_sun = |sx: f32, sy: f32, r: f32| -> Result<()> {
        c.radial_ellipse(
            point(sx, sy),
            r * 1.65,
            r * 1.65,
            rgba([251, 146, 60], 0.28),
            rgba([251, 146, 60], 0.0),
        )?;
        let box_rr = rounded(rect(sx - r, sy - r, sx + r, sy + r), r);
        c.linear_round_rect(
            box_rr,
            D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: point(sx - r * 0.7, sy - r * 0.7),
                endPoint: point(sx + r * 0.7, sy + r * 0.7),
            },
            &[
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: rgba([253, 224, 71], 1.0), // #fde047
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: rgba([249, 115, 22], 1.0), // #f97316
                },
            ],
        )
    };

    let draw_moon = |mx: f32, my: f32, r: f32| -> Result<()> {
        c.radial_ellipse(
            point(mx, my),
            r * 1.6,
            r * 1.6,
            rgba([250, 204, 21], 0.24),
            rgba([250, 204, 21], 0.0),
        )?;
        c.fill_circle(point(mx, my), r, rgba([253, 224, 71], 0.96))?;
        // 用柔和星点修饰晴夜
        c.fill_circle(point(mx - r * 1.35, my - r * 0.75), 1.6, rgba([253, 224, 71], 0.80))?;
        c.fill_circle(point(mx + r * 1.25, my - r * 1.05), 1.2, rgba([253, 224, 71], 0.65))
    };

    if is_clear {
        return if is_night {
            draw_moon(cx, cy, 15.0)
        } else {
            draw_sun(cx, cy, 16.5)
        };
    }

    // 多云/晴间多云：先画右上角太阳或月亮
    if !is_rain && !is_snow {
        if is_night {
            draw_moon(cx + 8.0, cy - 10.0, 10.0)?;
        } else {
            draw_sun(cx + 8.0, cy - 10.0, 11.5)?;
        }
    }

    // 饱满云朵主体（对齐原型 SVG `fill="currentColor" fill-opacity="0.92"`）
    let cloud_col = if light {
        rgba([100, 116, 139], 0.86)
    } else {
        fade(ink, 0.92)
    };
    let cy_cloud = if is_rain || is_snow { cy - 4.0 } else { cy + 3.0 };
    // 云朵柔和底投影
    c.solid_round_rect(
        rounded(rect(cx - 21., cy_cloud - 1., cx + 21., cy_cloud + 15.), 8.0),
        rgba([0, 0, 0], if light { 0.08 } else { 0.18 }),
    )?;
    c.solid_round_rect(
        rounded(rect(cx - 21., cy_cloud - 3., cx + 21., cy_cloud + 13.), 8.0),
        cloud_col,
    )?;
    c.fill_circle(point(cx - 9., cy_cloud - 5.), 10.5, cloud_col)?;
    c.fill_circle(point(cx + 4., cy_cloud - 8.), 12.0, cloud_col)?;
    c.fill_circle(point(cx + 13., cy_cloud - 2.), 8.5, cloud_col)?;

    if is_rain {
        let drop_col = rgba([56, 189, 248], 0.92);
        for dx in [-10.0, 0.0, 10.0] {
            c.stroke_line(
                point(cx + dx, cy_cloud + 17.0),
                point(cx + dx - 3.5, cy_cloud + 25.0),
                2.2,
                drop_col,
            )?;
        }
    } else if is_snow {
        let snow_col = rgba(if light { [56, 189, 248] } else { [224, 242, 254] }, 0.92);
        for (dx, dy) in [(-10.0, 19.0), (0.0, 23.0), (10.0, 19.0)] {
            c.fill_circle(point(cx + dx, cy_cloud + dy), 2.2, snow_col)?;
        }
    }
    Ok(())
}

/// 读取一次本机处理器型号简称（仅查询内存注册表并静态缓存，零重复系统调用）。
fn short_cpu_label() -> &'static str {
    static LABEL: OnceLock<String> = OnceLock::new();
    LABEL.get_or_init(|| {
        let mut buf = [0u16; 128];
        let mut bytes = (buf.len() * 2) as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                w!(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0"),
                w!("ProcessorNameString"),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut bytes),
            )
        };
        if status != ERROR_SUCCESS {
            return String::new();
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let raw = String::from_utf16_lossy(&buf[..len]);
        compact_cpu_name(&raw)
    })
}

fn compact_cpu_name(raw: &str) -> String {
    let cleaned = raw
        .replace("(R)", "")
        .replace("(TM)", "")
        .replace("(tm)", "")
        .replace("Processor", "")
        .replace("CPU", "");
    let before_at = cleaned.split('@').next().unwrap_or(&cleaned);
    let tokens: Vec<&str> = before_at
        .split_whitespace()
        .filter(|t| {
            !matches!(
                *t,
                "Intel" | "AMD" | "Gen" | "with" | "Radeon" | "Graphics"
            ) && !t.ends_with("th")
                && !t.ends_with("nd")
                && !t.ends_with("rd")
                && !t.ends_with("st")
                && !t.ends_with("-Core")
        })
        .collect();
    let joined = tokens.join(" ");
    let chars: Vec<char> = joined.trim().chars().collect();
    if chars.len() > 16 {
        chars[..16].iter().collect()
    } else {
        joined.trim().to_owned()
    }
}

fn hardware_footer_meta(cpu: f32, mem: f32) -> (String, String) {
    static CORES: OnceLock<u32> = OnceLock::new();
    let cores = *CORES.get_or_init(|| {
        let mut info = SYSTEM_INFO::default();
        unsafe { GetSystemInfo(&mut info) };
        info.dwNumberOfProcessors.max(1)
    });

    if !cpu.is_finite() && !mem.is_finite() {
        return ("CPU · 内存实时监控".into(), format!("{cores} 逻辑核心"));
    }

    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut status) }.is_ok() && status.ullTotalPhys > 0 {
        let total_gb = status.ullTotalPhys as f64 / (1024.0 * 1024.0 * 1024.0);
        let used_gb = status.ullTotalPhys.saturating_sub(status.ullAvailPhys) as f64
            / (1024.0 * 1024.0 * 1024.0);
        return (
            format!("内存 {used_gb:.1} / {total_gb:.0} GB"),
            format!("{cores} 核 · 实时采样"),
        );
    }
    ("CPU · 内存".into(), format!("{cores} 逻辑核心"))
}

/// 2024..=2045 权威农历位表 `(春节距1月1日偏移天数, 闰月序号 0=无, 各月大小月位掩码 1=30天/0=29天)`。
const LUNAR_TABLE_2024_2045: [(i32, u8, u16); 22] = [
    (40, 0, 0x06D2),  // 2024
    (28, 7, 0x0EA5),  // 2025 (闰六月 -> month index 7)
    (47, 0, 0x0725),  // 2026
    (36, 0, 0x064B),  // 2027
    (25, 6, 0x0C97),  // 2028
    (43, 0, 0x0CAB),  // 2029
    (33, 0, 0x055A),  // 2030
    (22, 4, 0x0AD6),  // 2031
    (41, 0, 0x0B69),  // 2032
    (30, 12, 0x1752), // 2033
    (49, 0, 0x0B52),  // 2034
    (38, 0, 0x0B25),  // 2035
    (27, 7, 0x1A4B),  // 2036
    (45, 0, 0x0A4B),  // 2037
    (34, 0, 0x04AB),  // 2038
    (23, 6, 0x055B),  // 2039
    (42, 0, 0x05AD),  // 2040
    (31, 0, 0x0B6A),  // 2041
    (21, 3, 0x1B52),  // 2042
    (40, 0, 0x0D92),  // 2043
    (29, 8, 0x1D25),  // 2044
    (47, 0, 0x0D25),  // 2045
];

pub(super) fn lunar_footer_text(year: i32, month: u32, day: u32) -> String {
    let today = civil_to_days(year, month, day);
    let lunar_part = resolve_lunar_date(year, today).unwrap_or_else(|| format!("{year} 年"));
    if let Some(term) = solar_term_note(year, month, day) {
        format!("{lunar_part} · {term}")
    } else {
        lunar_part
    }
}

fn resolve_lunar_date(gregorian_year: i32, today_days: i64) -> Option<String> {
    // 若在当年春节之前，归属上一农历年。
    for ly in [gregorian_year, gregorian_year - 1] {
        if !(2024..=2045).contains(&ly) {
            continue;
        }
        let (cny_offset, leap_idx, bits) = LUNAR_TABLE_2024_2045[(ly - 2024) as usize];
        let cny_days = civil_to_days(ly, 1, 1) + i64::from(cny_offset);
        if today_days < cny_days {
            continue;
        }
        let mut rem = (today_days - cny_days) as i32;
        let total_months: u8 = if leap_idx > 0 { 13 } else { 12 };
        for m_idx in 1..=total_months {
            let m_days = if (bits & (1 << (m_idx - 1))) != 0 {
                30
            } else {
                29
            };
            if rem < m_days {
                let is_leap = leap_idx > 0 && m_idx == leap_idx;
                let lunar_month = if leap_idx > 0 && m_idx >= leap_idx {
                    m_idx - 1
                } else {
                    m_idx
                };
                let m_names = [
                    "正月", "二月", "三月", "四月", "五月", "六月", "七月", "八月", "九月",
                    "十月", "十一月", "腊月",
                ];
                let m_str = m_names.get((lunar_month - 1) as usize).copied().unwrap_or("正月");
                let d_str = format_lunar_day((rem + 1) as u8);
                return Some(if is_leap {
                    format!("农历 闰{m_str}{d_str}")
                } else {
                    format!("农历 {m_str}{d_str}")
                });
            }
            rem -= m_days;
        }
    }
    None
}

fn format_lunar_day(d: u8) -> String {
    const DIGITS: [&str; 10] = ["一", "二", "三", "四", "五", "六", "七", "八", "九", "十"];
    match d {
        1..=10 => format!("初{}", DIGITS[(d - 1) as usize]),
        11..=19 => format!("十{}", DIGITS[(d - 11) as usize]),
        20 => "二十".into(),
        21..=29 => format!("廿{}", DIGITS[(d - 21) as usize]),
        30 => "三十".into(),
        _ => "初一".into(),
    }
}

/// 21 世纪二十四节气寿星定气公式（命中节气当日或次日时给出雅致提示，如 `冬至` / `冬至次日`）。
fn solar_term_note(year: i32, month: u32, day: u32) -> Option<String> {
    if !(2001..=2099).contains(&year) || !(1..=12).contains(&month) {
        return None;
    }
    const TERMS: [(&str, f32); 24] = [
        ("小寒", 5.4055),
        ("大寒", 20.12),
        ("立春", 3.87),
        ("雨水", 18.73),
        ("惊蛰", 5.63),
        ("春分", 20.646),
        ("清明", 4.81),
        ("谷雨", 20.1),
        ("立夏", 5.52),
        ("小满", 21.04),
        ("芒种", 5.678),
        ("夏至", 21.37),
        ("小暑", 7.108),
        ("大暑", 22.83),
        ("立秋", 7.5),
        ("处暑", 23.13),
        ("白露", 7.646),
        ("秋分", 23.042),
        ("寒露", 8.318),
        ("霜降", 23.438),
        ("立冬", 7.438),
        ("小雪", 22.36),
        ("大雪", 7.18),
        ("冬至", 21.94),
    ];
    let y = (year % 100) as f32;
    let base = ((month - 1) * 2) as usize;
    for idx in [base, base + 1] {
        let (name, c_val) = TERMS[idx];
        let leap_corr = ((year % 100 - if idx < 4 { 1 } else { 0 }) / 4) as i32;
        let term_day = (y * 0.2422 + c_val).floor() as i32 - leap_corr;
        let d = day as i32;
        if d == term_day {
            return Some(name.into());
        }
        if d == term_day + 1 {
            return Some(format!("{name}次日"));
        }
    }
    None
}

fn upcoming_festival_badge(year: i32, month: u32, day: u32) -> String {
    let today = civil_to_days(year, month, day);
    // 优先展示距元旦（<= 45 天时）或最近春节/元旦倒计时
    let ny_days = civil_to_days(year + 1, 1, 1) - today;
    if ny_days <= 45 {
        return if ny_days == 0 {
            "今日元旦".into()
        } else {
            format!("距元旦 {ny_days} 天")
        };
    }
    for ly in [year, year + 1] {
        if (2024..=2045).contains(&ly) {
            let (offset, _, _) = LUNAR_TABLE_2024_2045[(ly - 2024) as usize];
            let cny = civil_to_days(ly, 1, 1) + i64::from(offset);
            if cny >= today && cny - today <= 60 {
                let diff = cny - today;
                return if diff == 0 {
                    "今日春节".into()
                } else {
                    format!("距春节 {diff} 天")
                };
            }
        }
    }
    format!("距元旦 {ny_days} 天")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lunar_calendar_matches_prototype_solstice_date() {
        assert_eq!(
            lunar_footer_text(2026, 12, 23),
            "农历 十一月十五 · 冬至次日"
        );
        assert_eq!(upcoming_festival_badge(2026, 12, 23), "距元旦 9 天");
    }
}
