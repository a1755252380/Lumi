//! 9 号组件：载体 B · 独立桌面歌词组件（4 种容器构型统一路由，复用宿主 `lumi-lyrics` 渲染内核）。

use lumi_core::{config::DesktopWidgets, desktop_layout::WidgetSizeClass};
use windows::{Win32::Graphics::Direct2D::Common::D2D_RECT_F, core::Result};

use crate::widgets::{Data, primitives::WidgetDrawCtx};

use super::{lyrics_card_borderless, lyrics_split_vinyl};

/// 计算独立桌面歌词组件中留给 `lumi-lyrics::LyricsEngine` 的安全绘制区域（卡片本地 DIP 坐标）。
///
/// 遵循严格依赖方向：`lumi-render` 不反向依赖 `lumi-lyrics`，由宿主在物理材质底板绘制后叠加渲染歌词。
pub fn content_rect(
    size_class: WidgetSizeClass,
    style_variant: &str,
    show_controls: bool,
) -> D2D_RECT_F {
    match style_variant {
        "split" | "vinyl" => {
            lyrics_split_vinyl::content_rect(size_class, style_variant, show_controls)
        }
        _ => lyrics_card_borderless::content_rect(size_class, style_variant, show_controls),
    }
}

pub fn draw(ctx: &WidgetDrawCtx, cfg: &DesktopWidgets, data: &Data) -> Result<()> {
    match ctx.style_variant {
        "split" | "vinyl" => lyrics_split_vinyl::draw(ctx, cfg, data),
        _ => lyrics_card_borderless::draw(ctx, cfg, data),
    }
}
