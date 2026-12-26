//! 桌面组件统一 Direct2D 矢量图标库（24×24 标准视口，彻底替代系统 Emoji）。

use lumi_core::event::DeviceKind;
use windows::{
    Win32::Graphics::Direct2D::{
        Common::{D2D_POINT_2F, D2D_RECT_F, D2D1_COLOR_F},
        D2D1_ROUNDED_RECT,
    },
    core::Result,
};

use crate::canvas::Canvas;

/// 桌面组件标准矢量图标枚举。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VectorIcon {
    // 天气
    Sun,
    PartlyCloudy,
    Cloud,
    Rain,
    Snow,
    Thunder,
    Fog,
    Moon,
    Sunrise,
    Sunset,
    Wind,
    Droplet,
    // 媒体
    Play,
    Pause,
    Prev,
    Next,
    Disc,
    // 外设与硬件
    Mouse,
    Keyboard,
    Gamepad,
    Headset,
    Earbuds,
    Pen,
    Bolt,
    Battery,
    Cpu,
    // 通用
    Calendar,
    Check,
    Circle,
    Lock,
    Unlock,
    Gear,
    Flame,
    TrendUp,
    TrendDown,
    Clock,
    Chat,
    Sparkle,
    ChevronLeft,
    ChevronRight,
    Refresh,
    Pin,
    EyeOff,
}

impl VectorIcon {
    /// 全部内置图标列表（用于测试与图标巡检）。
    pub const ALL: [Self; 43] = [
        Self::Sun,
        Self::PartlyCloudy,
        Self::Cloud,
        Self::Rain,
        Self::Snow,
        Self::Thunder,
        Self::Fog,
        Self::Moon,
        Self::Sunrise,
        Self::Sunset,
        Self::Wind,
        Self::Droplet,
        Self::Play,
        Self::Pause,
        Self::Prev,
        Self::Next,
        Self::Disc,
        Self::Mouse,
        Self::Keyboard,
        Self::Gamepad,
        Self::Headset,
        Self::Earbuds,
        Self::Pen,
        Self::Bolt,
        Self::Battery,
        Self::Cpu,
        Self::Calendar,
        Self::Check,
        Self::Circle,
        Self::Lock,
        Self::Unlock,
        Self::Gear,
        Self::Flame,
        Self::TrendUp,
        Self::TrendDown,
        Self::Clock,
        Self::Chat,
        Self::Sparkle,
        Self::ChevronLeft,
        Self::ChevronRight,
        Self::Refresh,
        Self::Pin,
        Self::EyeOff,
    ];

    /// 将 WMO 天气代码映射为对应的矢量天气图标。
    pub const fn from_weather_code(code: u16, is_night: bool) -> Self {
        match code {
            0 => {
                if is_night {
                    Self::Moon
                } else {
                    Self::Sun
                }
            }
            1 | 2 => Self::PartlyCloudy,
            3 => Self::Cloud,
            45 | 48 => Self::Fog,
            51..=67 | 80..=82 => Self::Rain,
            71..=77 | 85 | 86 => Self::Snow,
            95..=99 => Self::Thunder,
            _ => {
                if is_night {
                    Self::Moon
                } else {
                    Self::PartlyCloudy
                }
            }
        }
    }

    /// 将无线外设类型映射为对应的矢量图标。
    pub const fn from_device_kind(kind: DeviceKind) -> Self {
        match kind {
            DeviceKind::Mouse => Self::Mouse,
            DeviceKind::Keyboard => Self::Keyboard,
            DeviceKind::Controller => Self::Gamepad,
            DeviceKind::Headset => Self::Headset,
            DeviceKind::Earbuds => Self::Earbuds,
            DeviceKind::Unknown => Self::Battery,
        }
    }
}

struct IconBox {
    ox: f32,
    oy: f32,
    s: f32,
    sw: f32,
}

impl IconBox {
    fn from_rect(rect: D2D_RECT_F, stroke_w: f32) -> Option<Self> {
        let w = rect.right - rect.left;
        let h = rect.bottom - rect.top;
        let side = w.min(h);
        if side <= 1.0 {
            return None;
        }
        let s = side / 24.0;
        let ox = rect.left + (w - side) * 0.5;
        let oy = rect.top + (h - side) * 0.5;
        let sw = if stroke_w > 0.0 {
            stroke_w.max(0.75)
        } else {
            (1.65 * s).clamp(1.0, 3.0)
        };
        Some(Self { ox, oy, s, sw })
    }

    #[inline]
    fn pt(&self, x: f32, y: f32) -> D2D_POINT_2F {
        D2D_POINT_2F {
            x: self.ox + x * self.s,
            y: self.oy + y * self.s,
        }
    }

    #[inline]
    fn xy(&self, x: f32, y: f32) -> (f32, f32) {
        (self.ox + x * self.s, self.oy + y * self.s)
    }

    #[inline]
    fn r(&self, v: f32) -> f32 {
        v * self.s
    }

    #[inline]
    fn rrect(&self, x: f32, y: f32, w: f32, h: f32, radius: f32) -> D2D1_ROUNDED_RECT {
        D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: self.ox + x * self.s,
                top: self.oy + y * self.s,
                right: self.ox + (x + w) * self.s,
                bottom: self.oy + (y + h) * self.s,
            },
            radiusX: radius * self.s,
            radiusY: radius * self.s,
        }
    }

    fn line(&self, c: &Canvas, x0: f32, y0: f32, x1: f32, y1: f32, color: D2D1_COLOR_F) -> Result<()> {
        c.stroke_line(self.pt(x0, y0), self.pt(x1, y1), self.sw, color)
    }

    fn polyline(&self, c: &Canvas, pts: &[(f32, f32)], color: D2D1_COLOR_F) -> Result<()> {
        let mapped: Vec<(f32, f32)> = pts.iter().map(|&(x, y)| self.xy(x, y)).collect();
        c.stroke_polyline(&mapped, self.sw, color)
    }

    fn polygon(&self, c: &Canvas, pts: &[(f32, f32)], color: D2D1_COLOR_F) -> Result<()> {
        let mapped: Vec<D2D_POINT_2F> = pts.iter().map(|&(x, y)| self.pt(x, y)).collect();
        c.fill_polygon(&mapped, color)
    }
}

#[inline]
fn fade(mut c: D2D1_COLOR_F, a: f32) -> D2D1_COLOR_F {
    c.a = (c.a * a).clamp(0.0, 1.0);
    c
}

/// 在 `rect` 内居中绘制纯 Direct2D 矢量图标（24×24 等比缩放，支持主辅双色）。
pub fn draw_vector_icon(
    c: &Canvas,
    icon: VectorIcon,
    rect: D2D_RECT_F,
    primary: D2D1_COLOR_F,
    secondary: Option<D2D1_COLOR_F>,
    stroke_w: f32,
) -> Result<()> {
    let Some(b) = IconBox::from_rect(rect, stroke_w) else {
        return Ok(());
    };
    let sec = secondary.unwrap_or_else(|| fade(primary, 0.55));

    match icon {
        VectorIcon::Sun => {
            c.fill_circle(b.pt(12.0, 12.0), b.r(4.4), fade(sec, 0.32))?;
            c.stroke_circle(b.pt(12.0, 12.0), b.r(4.4), b.sw, primary)?;
            for i in 0..8 {
                let rad = (i as f32 * 45.0).to_radians();
                let (dx, dy) = (rad.cos(), rad.sin());
                b.line(
                    c,
                    12.0 + dx * 6.8,
                    12.0 + dy * 6.8,
                    12.0 + dx * 9.6,
                    12.0 + dy * 9.6,
                    primary,
                )?;
            }
        }
        VectorIcon::PartlyCloudy => {
            // 左上暖阳
            c.fill_circle(b.pt(9.2, 8.6), b.r(3.2), fade(sec, 0.36))?;
            c.stroke_circle(b.pt(9.2, 8.6), b.r(3.2), b.sw * 0.9, sec)?;
            for &(a_deg, r0, r1) in &[
                (-90.0f32, 4.9, 6.2),
                (-135.0, 4.9, 6.1),
                (180.0, 4.9, 6.2),
                (-45.0, 4.9, 6.0),
            ] {
                let rad = a_deg.to_radians();
                b.line(
                    c,
                    9.2 + rad.cos() * r0,
                    8.6 + rad.sin() * r0,
                    9.2 + rad.cos() * r1,
                    8.6 + rad.sin() * r1,
                    sec,
                )?;
            }
            // 前景云朵
            draw_cloud_shape(c, &b, 0.5, 2.0, primary, sec)?;
        }
        VectorIcon::Cloud => {
            draw_cloud_shape(c, &b, 0.0, 0.5, primary, sec)?;
        }
        VectorIcon::Rain => {
            draw_cloud_shape(c, &b, 0.0, -2.2, primary, sec)?;
            for &(x, y0, y1) in &[(8.5, 17.5, 20.8), (12.5, 18.0, 21.5), (16.5, 17.5, 20.8)] {
                b.line(c, x, y0, x - 1.1, y1, sec)?;
            }
        }
        VectorIcon::Snow => {
            draw_cloud_shape(c, &b, 0.0, -2.5, primary, sec)?;
            for &(cx, cy) in &[(8.5, 19.2), (12.5, 20.2), (16.5, 19.2)] {
                c.fill_circle(b.pt(cx, cy), b.r(1.15), sec)?;
            }
        }
        VectorIcon::Thunder => {
            draw_cloud_shape(c, &b, 0.0, -2.6, primary, sec)?;
            b.polygon(
                c,
                &[
                    (13.2, 14.4),
                    (9.6, 18.8),
                    (12.2, 18.8),
                    (11.1, 22.2),
                    (15.2, 17.5),
                    (12.6, 17.5),
                ],
                sec,
            )?;
        }
        VectorIcon::Fog => {
            draw_cloud_shape(c, &b, 0.0, -3.2, primary, sec)?;
            b.line(c, 5.0, 17.2, 19.0, 17.2, sec)?;
            b.line(c, 6.8, 20.2, 17.2, 20.2, fade(sec, 0.78))?;
        }
        VectorIcon::Moon => {
            // 新月弯钩 + 点缀星芒
            c.stroke_arc(b.pt(12.2, 12.2), b.r(7.6), 55.0, 225.0, b.sw, primary)?;
            c.stroke_arc(b.pt(15.2, 9.5), b.r(5.6), 115.0, 118.0, b.sw, primary)?;
            c.fill_circle(b.pt(17.5, 6.2), b.r(1.1), sec)?;
        }
        VectorIcon::Sunrise | VectorIcon::Sunset => {
            c.stroke_arc(b.pt(12.0, 16.5), b.r(4.6), 180.0, 180.0, b.sw, primary)?;
            b.line(c, 3.0, 16.5, 21.0, 16.5, primary)?;
            b.line(c, 5.5, 20.0, 18.5, 20.0, sec)?;
            for &(a_deg, r0, r1) in &[(-140.0f32, 6.4, 7.8), (-40.0, 6.4, 7.8)] {
                let rad = a_deg.to_radians();
                b.line(
                    c,
                    12.0 + rad.cos() * r0,
                    16.5 + rad.sin() * r0,
                    12.0 + rad.cos() * r1,
                    16.5 + rad.sin() * r1,
                    sec,
                )?;
            }
            // 中央方向箭头
            b.line(c, 12.0, 4.0, 12.0, 9.2, sec)?;
            if icon == VectorIcon::Sunrise {
                b.polyline(c, &[(9.5, 6.5), (12.0, 4.0), (14.5, 6.5)], sec)?;
            } else {
                b.polyline(c, &[(9.5, 6.8), (12.0, 9.3), (14.5, 6.8)], sec)?;
            }
        }
        VectorIcon::Wind => {
            b.line(c, 3.0, 9.0, 14.5, 9.0, primary)?;
            c.stroke_arc(b.pt(14.5, 6.7), b.r(2.3), -120.0, 210.0, b.sw, primary)?;
            b.line(c, 3.0, 13.0, 18.5, 13.0, primary)?;
            c.stroke_arc(b.pt(18.5, 10.6), b.r(2.4), -120.0, 210.0, b.sw, primary)?;
            b.line(c, 3.0, 17.0, 12.5, 17.0, sec)?;
            c.stroke_arc(b.pt(12.5, 19.0), b.r(2.0), -90.0, 210.0, b.sw, sec)?;
        }
        VectorIcon::Droplet => {
            b.polyline(c, &[(12.0, 3.5), (6.5, 12.6)], primary)?;
            b.polyline(c, &[(12.0, 3.5), (17.5, 12.6)], primary)?;
            c.stroke_arc(b.pt(12.0, 14.5), b.r(5.8), -18.0, 216.0, b.sw, primary)?;
            c.stroke_arc(b.pt(11.6, 15.0), b.r(3.0), 120.0, 75.0, b.sw * 0.8, sec)?;
        }
        VectorIcon::Play => {
            b.polygon(c, &[(7.5, 5.2), (19.2, 12.0), (7.5, 18.8)], primary)?;
        }
        VectorIcon::Pause => {
            c.solid_round_rect(b.rrect(6.2, 5.2, 4.0, 13.6, 1.3), primary)?;
            c.solid_round_rect(b.rrect(13.8, 5.2, 4.0, 13.6, 1.3), primary)?;
        }
        VectorIcon::Prev => {
            b.polygon(c, &[(18.2, 5.8), (9.4, 12.0), (18.2, 18.2)], primary)?;
            c.solid_round_rect(b.rrect(5.6, 5.8, 2.2, 12.4, 1.0), primary)?;
        }
        VectorIcon::Next => {
            b.polygon(c, &[(5.8, 5.8), (14.6, 12.0), (5.8, 18.2)], primary)?;
            c.solid_round_rect(b.rrect(16.2, 5.8, 2.2, 12.4, 1.0), primary)?;
        }
        VectorIcon::Disc => {
            c.stroke_circle(b.pt(12.0, 12.0), b.r(8.8), b.sw, primary)?;
            c.stroke_arc(b.pt(12.0, 12.0), b.r(5.8), -40.0, 80.0, b.sw * 0.75, sec)?;
            c.stroke_arc(b.pt(12.0, 12.0), b.r(5.8), 140.0, 80.0, b.sw * 0.75, sec)?;
            c.stroke_circle(b.pt(12.0, 12.0), b.r(2.4), b.sw, primary)?;
        }
        VectorIcon::Mouse => {
            c.stroke_round_rect(b.rrect(6.2, 3.2, 11.6, 17.6, 5.8), primary, b.sw)?;
            b.line(c, 12.0, 7.0, 12.0, 10.6, sec)?;
        }
        VectorIcon::Keyboard => {
            c.stroke_round_rect(b.rrect(2.6, 6.0, 18.8, 12.0, 2.4), primary, b.sw)?;
            for x in [6.2, 9.8, 13.4, 17.0] {
                c.fill_circle(b.pt(x, 10.0), b.r(0.95), sec)?;
            }
            b.line(c, 7.2, 14.4, 16.8, 14.4, primary)?;
        }
        VectorIcon::Gamepad => {
            c.stroke_round_rect(b.rrect(2.6, 7.0, 18.8, 10.2, 5.0), primary, b.sw)?;
            b.line(c, 7.8, 10.1, 7.8, 14.1, primary)?;
            b.line(c, 5.8, 12.1, 9.8, 12.1, primary)?;
            c.fill_circle(b.pt(15.2, 10.9), b.r(1.05), sec)?;
            c.fill_circle(b.pt(17.5, 13.1), b.r(1.05), sec)?;
        }
        VectorIcon::Headset => {
            c.stroke_arc(b.pt(12.0, 12.8), b.r(7.8), 180.0, 180.0, b.sw, primary)?;
            c.stroke_round_rect(b.rrect(3.2, 12.6, 3.8, 6.2, 1.8), primary, b.sw)?;
            c.stroke_round_rect(b.rrect(17.0, 12.6, 3.8, 6.2, 1.8), primary, b.sw)?;
        }
        VectorIcon::Earbuds => {
            c.stroke_circle(b.pt(7.6, 9.0), b.r(3.2), b.sw, primary)?;
            b.line(c, 7.6, 12.2, 7.6, 18.8, primary)?;
            c.stroke_circle(b.pt(16.4, 9.0), b.r(3.2), b.sw, primary)?;
            b.line(c, 16.4, 12.2, 16.4, 18.8, primary)?;
            c.fill_circle(b.pt(7.6, 9.0), b.r(1.1), sec)?;
            c.fill_circle(b.pt(16.4, 9.0), b.r(1.1), sec)?;
        }
        VectorIcon::Pen => {
            b.polyline(
                c,
                &[(16.6, 3.8), (20.2, 7.4), (8.6, 19.0), (4.2, 19.8), (5.0, 15.4), (16.6, 3.8)],
                primary,
            )?;
            b.line(c, 13.8, 6.6, 17.4, 10.2, sec)?;
        }
        VectorIcon::Bolt => {
            b.polygon(
                c,
                &[
                    (13.2, 2.4),
                    (4.8, 13.6),
                    (11.4, 13.6),
                    (10.4, 21.6),
                    (19.2, 10.2),
                    (12.6, 10.2),
                ],
                primary,
            )?;
        }
        VectorIcon::Battery => {
            c.stroke_round_rect(b.rrect(2.8, 7.2, 16.2, 9.6, 2.0), primary, b.sw)?;
            c.solid_round_rect(b.rrect(19.6, 10.0, 1.8, 4.0, 0.7), primary)?;
            c.solid_round_rect(b.rrect(5.2, 9.6, 9.4, 4.8, 1.0), sec)?;
        }
        VectorIcon::Cpu => {
            c.stroke_round_rect(b.rrect(6.2, 6.2, 11.6, 11.6, 2.0), primary, b.sw)?;
            c.stroke_round_rect(b.rrect(9.6, 9.6, 4.8, 4.8, 0.8), sec, b.sw * 0.9)?;
            for p in [9.2, 14.8] {
                b.line(c, p, 2.8, p, 6.0, primary)?;
                b.line(c, p, 18.0, p, 21.2, primary)?;
                b.line(c, 2.8, p, 6.0, p, primary)?;
                b.line(c, 18.0, p, 21.2, p, primary)?;
            }
        }
        VectorIcon::Calendar => {
            c.stroke_round_rect(b.rrect(3.2, 5.2, 17.6, 15.6, 2.5), primary, b.sw)?;
            b.line(c, 8.0, 3.0, 8.0, 6.8, primary)?;
            b.line(c, 16.0, 3.0, 16.0, 6.8, primary)?;
            b.line(c, 3.4, 10.2, 20.6, 10.2, sec)?;
        }
        VectorIcon::Check => {
            b.polyline(c, &[(5.2, 12.6), (10.0, 17.4), (19.0, 7.2)], primary)?;
        }
        VectorIcon::Circle => {
            c.stroke_circle(b.pt(12.0, 12.0), b.r(8.4), b.sw, primary)?;
        }
        VectorIcon::Lock => {
            c.stroke_round_rect(b.rrect(5.2, 11.0, 13.6, 9.8, 2.4), primary, b.sw)?;
            c.stroke_arc(b.pt(12.0, 11.0), b.r(4.0), 180.0, 180.0, b.sw, primary)?;
            c.fill_circle(b.pt(12.0, 15.8), b.r(1.3), sec)?;
        }
        VectorIcon::Unlock => {
            c.stroke_round_rect(b.rrect(5.2, 11.0, 13.6, 9.8, 2.4), primary, b.sw)?;
            c.stroke_arc(b.pt(12.0, 11.0), b.r(4.0), 180.0, 135.0, b.sw, primary)?;
            c.fill_circle(b.pt(12.0, 15.8), b.r(1.3), sec)?;
        }
        VectorIcon::Gear => {
            c.stroke_circle(b.pt(12.0, 12.0), b.r(3.2), b.sw, primary)?;
            c.stroke_circle(b.pt(12.0, 12.0), b.r(6.6), b.sw, primary)?;
            for i in 0..8 {
                let rad = (i as f32 * 45.0).to_radians();
                b.line(
                    c,
                    12.0 + rad.cos() * 6.8,
                    12.0 + rad.sin() * 6.8,
                    12.0 + rad.cos() * 9.4,
                    12.0 + rad.sin() * 9.4,
                    primary,
                )?;
            }
        }
        VectorIcon::Flame => {
            b.polygon(
                c,
                &[
                    (12.4, 3.0),
                    (16.6, 8.2),
                    (18.2, 13.6),
                    (16.2, 18.8),
                    (12.0, 20.8),
                    (7.8, 18.8),
                    (6.0, 14.0),
                    (8.4, 8.8),
                    (10.4, 11.0),
                ],
                primary,
            )?;
            b.polygon(
                c,
                &[(12.2, 11.4), (14.4, 15.2), (12.0, 18.4), (9.8, 15.4)],
                sec,
            )?;
        }
        VectorIcon::TrendUp => {
            b.polyline(c, &[(3.5, 16.5), (9.5, 10.5), (13.5, 14.2), (20.2, 7.2)], primary)?;
            b.polyline(c, &[(15.0, 7.2), (20.2, 7.2), (20.2, 12.4)], primary)?;
        }
        VectorIcon::TrendDown => {
            b.polyline(c, &[(3.5, 7.5), (9.5, 13.5), (13.5, 9.8), (20.2, 16.8)], primary)?;
            b.polyline(c, &[(15.0, 16.8), (20.2, 16.8), (20.2, 11.6)], primary)?;
        }
        VectorIcon::Clock => {
            c.stroke_circle(b.pt(12.0, 12.0), b.r(8.6), b.sw, primary)?;
            b.polyline(c, &[(12.0, 7.0), (12.0, 12.2), (15.8, 14.4)], primary)?;
        }
        VectorIcon::Chat => {
            c.stroke_arc(b.pt(12.0, 11.6), b.r(8.2), -210.0, 315.0, b.sw, primary)?;
            b.polyline(c, &[(6.0, 17.0), (4.4, 20.4), (8.8, 19.0)], primary)?;
            c.fill_circle(b.pt(9.0, 11.6), b.r(1.0), sec)?;
            c.fill_circle(b.pt(12.0, 11.6), b.r(1.0), sec)?;
            c.fill_circle(b.pt(15.0, 11.6), b.r(1.0), sec)?;
        }
        VectorIcon::Sparkle => {
            b.polygon(
                c,
                &[
                    (12.0, 3.0),
                    (14.3, 9.7),
                    (21.0, 12.0),
                    (14.3, 14.3),
                    (12.0, 21.0),
                    (9.7, 14.3),
                    (3.0, 12.0),
                    (9.7, 9.7),
                ],
                primary,
            )?;
        }
        VectorIcon::ChevronLeft => {
            b.polyline(c, &[(15.0, 6.0), (9.0, 12.0), (15.0, 18.0)], primary)?;
        }
        VectorIcon::ChevronRight => {
            b.polyline(c, &[(9.0, 6.0), (15.0, 12.0), (9.0, 18.0)], primary)?;
        }
        VectorIcon::Refresh => {
            c.stroke_arc(b.pt(12.0, 12.0), b.r(7.6), -40.0, 295.0, b.sw, primary)?;
            b.polyline(c, &[(19.4, 4.4), (19.4, 9.4), (14.4, 9.4)], primary)?;
        }
        VectorIcon::Pin => {
            b.line(c, 12.0, 15.8, 12.0, 21.2, primary)?;
            b.line(c, 6.2, 15.6, 17.8, 15.6, primary)?;
            b.polyline(
                c,
                &[(8.0, 4.6), (16.0, 4.6), (14.8, 11.2), (17.4, 15.6), (6.6, 15.6), (9.2, 11.2), (8.0, 4.6)],
                primary,
            )?;
        }
        VectorIcon::EyeOff => {
            c.stroke_arc(b.pt(12.0, 13.0), b.r(7.6), 205.0, 130.0, b.sw, primary)?;
            c.stroke_arc(b.pt(12.0, 11.0), b.r(7.6), 25.0, 130.0, b.sw, sec)?;
            c.stroke_circle(b.pt(12.0, 12.0), b.r(2.4), b.sw * 0.9, sec)?;
            b.line(c, 4.2, 4.2, 19.8, 19.8, primary)?;
        }
    }
    Ok(())
}

fn draw_cloud_shape(
    c: &Canvas,
    b: &IconBox,
    dx: f32,
    dy: f32,
    primary: D2D1_COLOR_F,
    sec: D2D1_COLOR_F,
) -> Result<()> {
    // 柔雾填充 + 流畅三圆弧轮廓
    let fill = fade(sec, 0.18);
    c.fill_circle(b.pt(12.0 + dx, 11.2 + dy), b.r(4.4), fill)?;
    c.fill_circle(b.pt(8.2 + dx, 13.6 + dy), b.r(3.2), fill)?;
    c.fill_circle(b.pt(16.0 + dx, 13.6 + dy), b.r(3.2), fill)?;

    c.stroke_arc(b.pt(12.2 + dx, 11.4 + dy), b.r(4.6), 192.0, 154.0, b.sw, primary)?;
    c.stroke_arc(b.pt(8.2 + dx, 13.8 + dy), b.r(3.2), 90.0, 170.0, b.sw, primary)?;
    c.stroke_arc(b.pt(16.2 + dx, 13.8 + dy), b.r(3.2), -70.0, 160.0, b.sw, primary)?;
    b.line(c, 8.2 + dx, 17.0 + dy, 16.2 + dx, 17.0 + dy, primary)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::offscreen::OffscreenSurface;

    #[test]
    fn weather_and_device_icon_mappings_cover_all_cases() {
        assert_eq!(VectorIcon::from_weather_code(0, false), VectorIcon::Sun);
        assert_eq!(VectorIcon::from_weather_code(0, true), VectorIcon::Moon);
        assert_eq!(VectorIcon::from_weather_code(63, false), VectorIcon::Rain);
        assert_eq!(VectorIcon::from_weather_code(95, false), VectorIcon::Thunder);
        assert_eq!(VectorIcon::from_device_kind(DeviceKind::Mouse), VectorIcon::Mouse);
        assert_eq!(VectorIcon::from_device_kind(DeviceKind::Earbuds), VectorIcon::Earbuds);
    }

    #[test]
    #[ignore = "需要 Direct3D 离屏绘制"]
    fn every_vector_icon_renders_non_empty_pixels() {
        let surface = OffscreenSurface::new(32, 32).unwrap();
        let mut pixels = vec![0u8; 32 * 32 * 4];
        let rect = D2D_RECT_F {
            left: 4.0,
            top: 4.0,
            right: 28.0,
            bottom: 28.0,
        };
        let fg = D2D1_COLOR_F {
            r: 0.95,
            g: 0.97,
            b: 1.0,
            a: 1.0,
        };
        for icon in VectorIcon::ALL {
            surface
                .draw_rgba(96, &mut pixels, |c| {
                    draw_vector_icon(c, icon, rect, fg, None, 1.65)
                })
                .unwrap();
            assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[3] > 0), "{icon:?}");
        }
    }
}
