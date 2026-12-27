pub mod bridge;
pub mod bubble;
pub mod copy_engine;
pub mod slots;
mod indicators;
#[allow(
    clippy::collapsible_if,
    clippy::type_complexity,
    clippy::double_ended_iterator_last
)]
pub mod lyrics;
mod motion;
pub mod robot;
pub use robot::{GestureOverride, ReactionPriority, RobotFx, RobotMood};
mod robot_face;

use std::sync::Arc;
use lumi_core::event::ArtworkBitmap;

fn rasterize_artwork(svg: &str, width: u32, height: u32) -> Option<Arc<ArtworkBitmap>> {
    let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)?;
    let transform = resvg::tiny_skia::Transform::from_scale(
        width as f32 / tree.size().width(),
        height as f32 / tree.size().height(),
    );
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let mut pixels = pixmap.take();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Some(Arc::new(ArtworkBitmap { width, height, pixels }))
}

#[allow(
    clippy::collapsible_if,
    clippy::chunks_exact_to_as_chunks,
    clippy::unnecessary_sort_by,
    clippy::type_complexity,
    clippy::too_many_arguments,
    clippy::large_enum_variant,
    clippy::double_ended_iterator_last
)]
pub mod music;
#[allow(clippy::collapsible_if, clippy::chunks_exact_to_as_chunks)]
mod smtc;
mod state;
mod mailbox;
mod salary_fx;
mod quota_windows;
mod view;
#[allow(clippy::chunks_exact_to_as_chunks, clippy::collapsible_if)]
pub mod wnp;

pub use lumi_core::hotkey::parse_hotkey;
pub use indicators::{IndicatorMonitor, IndicatorThrottle};
pub use mailbox::MailFilter;
pub use motion::{Gesture, SqueezeLevel};
pub use music::{music_compat, music_volume};
pub use smtc::{native_highlight, qq_highlight, SmtcMonitor, extract_dominant_rgb, parse_domestic_lyric};
pub use state::{DockEdge, IslandMode, IslandPage, IslandState, IslandToast, angular_frequency_for_duration_ms};
pub use bubble::{
    BubbleAnchorMode, BubbleChannel, BubbleRequest, BubbleState, BubbleStyle, BubbleStyleMode,
    BubbleTone, BubbleWindowPlan, draw_bubble, plan_bubble_window,
};
pub use copy_engine::{
    BubbleCopyEngine, BubbleIntent, BubblePoolSource, BubbleSlots, MAX_BUBBLE_CHARS,
    sanitize_bubble_copy,
};
pub use view::{IslandFrame, IslandHit, LayoutTier, draw_island, hit_test};
