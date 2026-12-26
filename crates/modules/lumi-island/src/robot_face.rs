use std::sync::{Arc, OnceLock};

use lumi_core::{event::ArtworkBitmap, expressions::{Expression, FACES}};

type FaceCache = [OnceLock<Option<Arc<ArtworkBitmap>>>; FACES.len() * 2];
static LIGHT: FaceCache = [const { OnceLock::new() }; FACES.len() * 2];
static DARK: FaceCache = [const { OnceLock::new() }; FACES.len() * 2];

pub(crate) fn artwork(expression: Expression, light: bool, frame: usize) -> Option<&'static Arc<ArtworkBitmap>> {
    let face = expression.face();
    let frame = if face.has_alt_frame() { frame & 1 } else { 0 };
    let slot = (expression as usize) * 2 + frame;
    let (cache, ink) = if light { (&LIGHT, "#191b20") } else { (&DARK, "#f5f5f7") };
    cache[slot].get_or_init(|| rasterize(expression, ink, frame)).as_ref()
}

fn rasterize(expression: Expression, ink: &str, frame: usize) -> Option<Arc<ArtworkBitmap>> {
    let svg = expression.face().svg_frame(ink, frame);
    crate::rasterize_artwork(&svg, 144, 72)
}


#[cfg(test)]
mod tests {
    #[test]
    fn all_reference_faces_render() {
        for face in lumi_core::expressions::FACES.iter() {
            for frame in 0..=usize::from(face.has_alt_frame()) {
                let svg = face.svg_frame("#f5f5f7", frame);
                let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).unwrap();
                let mut pixmap = resvg::tiny_skia::Pixmap::new(48, 24).unwrap();
                resvg::render(&tree, resvg::tiny_skia::Transform::identity(), &mut pixmap.as_mut());
                assert!(pixmap.data().as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0), "{} (frame {frame})", face.name);
            }
        }
    }
}
