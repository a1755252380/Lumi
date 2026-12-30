//! 18 款桌面组件独立绘制路由（单点分发，每款组件完全隔离在各自文件中）。

use lumi_core::config::DesktopWidgets;
use windows::core::Result;

use super::{Data, primitives::WidgetDrawCtx};

pub mod aiquota;
pub mod battery;
pub mod calendar;
pub mod clock;
pub mod companion;
pub mod countdown;
pub mod focus;
pub mod hardware;
pub mod lyrics;
pub mod lyrics_card_borderless;
pub mod lyrics_split_vinyl;
pub mod mail;
pub mod mixer;
pub mod music;
pub mod note;
pub mod parcel;
pub mod photo;
pub mod todo;
pub mod water;
pub mod weather;

// 原型中的固定尺寸使用卡片局部 DIP，整体缩放由宿主统一处理。
fn rect(x: f32, y: f32, w: f32, h: f32) -> windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
    windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

/// 按 `kind: 0..=17` 路由到对应独立卡片的绘制入口。
pub fn draw(kind: usize, ctx: &WidgetDrawCtx, cfg: &DesktopWidgets, data: &Data) -> Result<()> {
    match kind {
        0 => clock::draw(ctx, cfg, data),
        1 => music::draw(ctx, cfg, data),
        2 => hardware::draw(ctx, cfg, data),
        3 => countdown::draw(ctx, cfg, data),
        4 => calendar::draw(ctx, cfg, data),
        5 => weather::draw(ctx, cfg, data),
        6 => battery::draw(ctx, cfg, data),
        7 => todo::draw(ctx, cfg, data),
        8 => companion::draw(ctx, cfg, data),
        9 => lyrics::draw(ctx, cfg, data),
        10 => focus::draw(ctx, cfg, data),
        11 => note::draw(ctx, cfg, data),
        12 => photo::draw(ctx, cfg, data),
        13 => mixer::draw(ctx, cfg, data),
        14 => aiquota::draw(ctx, cfg, data),
        15 => parcel::draw(ctx, cfg, data),
        16 => water::draw(ctx, cfg, data),
        17 => mail::draw(ctx, cfg, data),
        _ => Ok(()),
    }
}
