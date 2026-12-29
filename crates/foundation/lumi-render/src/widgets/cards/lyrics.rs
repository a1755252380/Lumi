//! 9 号组件：载体 B · 独立桌面歌词组件（7 种容器构型统一路由，复用宿主 `lumi-lyrics` 渲染内核）。

use lumi_core::{
    config::DesktopWidgets,
    desktop_layout::{WidgetSizeClass, resolve_known_style_variant},
};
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
    let resolved = resolve_known_style_variant(9, style_variant);
    match resolved {
        "split" | "vinyl" => {
            lyrics_split_vinyl::content_rect(size_class, resolved, show_controls)
        }
        _ => lyrics_card_borderless::content_rect(size_class, resolved, show_controls),
    }
}

pub fn draw(ctx: &WidgetDrawCtx, cfg: &DesktopWidgets, data: &Data) -> Result<()> {
    let resolved = resolve_known_style_variant(9, ctx.style_variant);
    match resolved {
        "split" | "vinyl" => lyrics_split_vinyl::draw(ctx, cfg, data),
        _ => lyrics_card_borderless::draw(ctx, cfg, data),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lyrics_style_variant_resolution_and_aliases() {
        assert_eq!(resolve_known_style_variant(9, "card"), "card");
        assert_eq!(resolve_known_style_variant(9, "fluid"), "card");
        assert_eq!(resolve_known_style_variant(9, "split"), "split");
        assert_eq!(resolve_known_style_variant(9, "vinyl"), "vinyl");
        assert_eq!(resolve_known_style_variant(9, "borderless"), "borderless");
        assert_eq!(resolve_known_style_variant(9, "orbit"), "orbit");
        assert_eq!(resolve_known_style_variant(9, "startrail"), "orbit");
        assert_eq!(resolve_known_style_variant(9, "ticket"), "ticket");
        assert_eq!(resolve_known_style_variant(9, "cassette"), "cassette");
        assert_eq!(resolve_known_style_variant(9, "unknown_style"), "card");
    }

    #[test]
    fn card_and_split_have_distinct_layouts() {
        for size in [
            WidgetSizeClass::Banner,
            WidgetSizeClass::Medium,
            WidgetSizeClass::Square,
            WidgetSizeClass::Wide,
        ] {
            let card_r = content_rect(size, "card", false);
            let split_r = content_rect(size, "split", false);
            assert!(
                split_r.left > card_r.left + 20.0,
                "split ({size:?}) should reserve left album sidebar: card.left={} split.left={}",
                card_r.left,
                split_r.left
            );
            assert!(
                card_r.top > split_r.top + 8.0,
                "card ({size:?}) should reserve top header row: card.top={} split.top={}",
                card_r.top,
                split_r.top
            );
        }
    }

    #[test]
    fn all_lyrics_styles_and_sizes_produce_valid_content_rects() {
        let styles = [
            "card",
            "fluid",
            "split",
            "vinyl",
            "borderless",
            "orbit",
            "startrail",
            "ticket",
            "cassette",
            "unknown",
        ];
        let sizes = [
            WidgetSizeClass::Small,
            WidgetSizeClass::Medium,
            WidgetSizeClass::Square,
            WidgetSizeClass::Wide,
            WidgetSizeClass::Banner,
        ];
        for style in styles {
            for size in sizes {
                let [w, h] = size.base_dimensions();
                for show_controls in [false, true] {
                    let r = content_rect(size, style, show_controls);
                    assert!(
                        r.right > r.left && r.bottom > r.top,
                        "invalid rect for {style}/{size:?}/controls={show_controls}: {r:?}"
                    );
                    assert!(
                        r.left >= 0.0 && r.top >= 0.0 && r.right <= w && r.bottom <= h,
                        "out of bounds rect for {style}/{size:?}/controls={show_controls}: {r:?} vs {w}x{h}"
                    );
                }
            }
        }
    }
}
