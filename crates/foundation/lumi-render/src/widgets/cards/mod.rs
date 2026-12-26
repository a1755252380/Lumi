//! 9 款桌面组件独立绘制路由（单点分发，每款组件完全隔离在各自文件中）。

use lumi_core::config::DesktopWidgets;
use windows::core::Result;

use super::{Data, primitives::WidgetDrawCtx};

pub mod battery;
pub mod calendar;
pub mod clock;
pub mod companion;
pub mod countdown;
pub mod hardware;
pub mod lyrics;
pub mod lyrics_card_borderless;
pub mod lyrics_split_vinyl;
pub mod music;
pub mod todo;
pub mod weather;

/// 按 `kind: 0..=9` 路由到对应独立卡片的绘制入口。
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
        _ => Ok(()),
    }
}
