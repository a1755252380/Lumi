use lumi_core::{
    config::DesktopLyrics,
    lyrics::{LyricFormat, LyricsLine, SharedLyrics, TimedSpan},
};
use lumi_lyrics::{LyricsEngine, LyricsFrameInput};
use lumi_render::offscreen::OffscreenSurface;
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

const WIDTH: u32 = 560;
const HEIGHT: u32 = 180;
const DEMO_DURATION_SECS: f32 = 18.0;

/// 设置中心「桌面歌词」模拟画布离屏预览渲染器（直接复用原生 `lumi-lyrics` 引擎）。
pub struct LyricsCanvas {
    surface: Option<OffscreenSurface>,
    engine: LyricsEngine,
    lyrics: SharedLyrics,
    frame: SharedPixelBuffer<Rgba8Pixel>,
    last_time: f32,
}

impl LyricsCanvas {
    pub fn new() -> Self {
        Self {
            surface: None,
            engine: LyricsEngine::new(),
            lyrics: build_demo_lyrics(),
            frame: SharedPixelBuffer::new(WIDTH, HEIGHT),
            last_time: 0.0,
        }
    }

    pub fn draw(
        &mut self,
        config: &DesktopLyrics,
        t: f32,
        wallpaper_light: bool,
    ) -> windows::core::Result<Image> {
        let dt = (t - self.last_time).clamp(0.01, 0.08);
        self.last_time = t;

        let light_mode = match config.theme_mode.as_str() {
            "light" => true,
            "dark" => false,
            _ => wallpaper_light,
        };

        // 在 4.0s..=15.0s 之间循环播放演示时间轴，覆盖逐字扫色、对唱与间奏呼吸。
        let cycle = (t * 0.85) % 10.5;
        let pos_secs = 4.2 + cycle;

        let surface = match &self.surface {
            Some(surface) => surface,
            None => self.surface.insert(OffscreenSurface::new(WIDTH, HEIGHT)?),
        };

        let result = surface.draw_rgba(96, self.frame.make_mut_bytes(), |canvas| {
            let input = LyricsFrameInput {
                width: WIDTH as f32,
                height: HEIGHT as f32,
                style: &config.style,
                render_mode: &config.render_mode,
                align: &config.align,
                font_size: config.font_size as f32,
                opacity: config.opacity.clamp(0.25, 1.0),
                show_translation: config.show_translation,
                light_mode,
                accent_rgb: Some([125, 211, 252]),
                lit_color_rgb: config.lit_color_rgb,
                dim_color_rgb: config.dim_color_rgb,
                artwork: None,
                lyrics: Some(&self.lyrics),
                pos_secs,
                duration_secs: Some(DEMO_DURATION_SECS),
                is_playing: true,
                dt_secs: dt,
                elapsed_secs: t,
                hover_point: None,
            };
            self.engine.draw(canvas, &input).map(|_| ())
        });
        if let Err(error) = result {
            self.surface = None;
            return Err(error);
        }

        Ok(Image::from_rgba8_premultiplied(self.frame.clone()))
    }
}

fn demo_spans(text: &str, start_ms: u32, total_ms: u32) -> Vec<TimedSpan> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    if chars.is_empty() {
        return Vec::new();
    }
    let step = (total_ms / chars.len() as u32).max(80);
    chars
        .iter()
        .enumerate()
        .map(|(i, &(from, ch))| {
            let to = from + ch.len_utf8();
            let s = start_ms + i as u32 * step;
            // 给第 3 个字留更长的延音，以便演示动感逐词弹跳与长音柔光。
            let extra = if i == 2 { 380 } else { 0 };
            TimedSpan {
                from,
                to,
                start_ms: s,
                end_ms: s + step + extra,
            }
        })
        .collect()
}

pub(crate) fn build_demo_lyrics() -> SharedLyrics {
    let l1 = "夜风轻轻拂过记忆边缘";
    let l2 = "星轨落在静谧的窗台";
    let l3 = "微光会照亮下一段旅程";
    let l4 = "愿晚风带走所有疲惫";
    SharedLyrics {
        title: "星轨微光".into(),
        artist: "Lumi".into(),
        format: LyricFormat::WordSynced,
        lines: vec![
            LyricsLine {
                t: 0.0,
                text: l1.into(),
                spans: demo_spans(l1, 0, 3200),
                translation: Some("The night breeze brushes the edge of memory".into()),
                bg_vocal: None,
                bg_spans: Vec::new(),
                is_duet: false,
                is_interlude: false,
            },
            LyricsLine {
                t: 4.0,
                text: l2.into(),
                spans: demo_spans(l2, 4000, 3600),
                translation: Some("Starlight settles softly on the window sill".into()),
                bg_vocal: Some("softly shimmering".into()),
                bg_spans: Vec::new(),
                is_duet: false,
                is_interlude: false,
            },
            LyricsLine {
                t: 8.6,
                text: l3.into(),
                spans: demo_spans(l3, 8600, 3400),
                translation: Some("A gentle glow lights up the next journey".into()),
                bg_vocal: None,
                bg_spans: Vec::new(),
                is_duet: true,
                is_interlude: false,
            },
            LyricsLine {
                t: 12.6,
                text: "· · ·".into(),
                spans: Vec::new(),
                translation: None,
                bg_vocal: None,
                bg_spans: Vec::new(),
                is_duet: false,
                is_interlude: true,
            },
            LyricsLine {
                t: 14.5,
                text: l4.into(),
                spans: demo_spans(l4, 14500, 3200),
                translation: Some("May the evening wind carry away all weariness".into()),
                bg_vocal: None,
                bg_spans: Vec::new(),
                is_duet: false,
                is_interlude: false,
            },
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_styles_render_distinct_non_empty_previews() {
        let mut frames = std::collections::HashSet::new();
        for style in DesktopLyrics::STYLES {
            let mut canvas = LyricsCanvas::new();
            let cfg = DesktopLyrics {
                style: style.into(),
                ..Default::default()
            };
            canvas.draw(&cfg, 2.0, false).unwrap();
            let bytes = canvas.frame.as_bytes();
            assert!(
                bytes.as_chunks::<4>().0.iter().any(|px| px[3] != 0),
                "empty preview for style {style}"
            );
            assert!(
                frames.insert(bytes.to_vec()),
                "duplicate preview for style {style}"
            );
        }
    }

    #[test]
    fn theme_mode_switches_between_dark_and_light_ink() {
        let mut canvas = LyricsCanvas::new();
        let dark_cfg = DesktopLyrics {
            theme_mode: "dark".into(),
            ..Default::default()
        };
        canvas.draw(&dark_cfg, 2.0, false).unwrap();
        let dark_bytes = canvas.frame.as_bytes().to_vec();

        let light_cfg = DesktopLyrics {
            theme_mode: "light".into(),
            ..Default::default()
        };
        canvas.draw(&light_cfg, 2.0, true).unwrap();
        let light_bytes = canvas.frame.as_bytes().to_vec();

        assert_ne!(dark_bytes, light_bytes);
    }
}
