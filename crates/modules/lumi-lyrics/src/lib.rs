pub mod spring;
pub mod styles;
pub mod tokenize;
mod editions;

use std::sync::Arc;

use lumi_core::{event::ArtworkBitmap, lyrics::SharedLyrics};
use lumi_render::canvas::Canvas;
use windows::{
    Win32::Graphics::Direct2D::{
        Common::{D2D_RECT_F, D2D1_COLOR_F},
        D2D1_ROUNDED_RECT,
    },
    core::Result,
};

use styles::{
    LyricStyleRenderer, cinema::CinemaRenderer, dual::DualRenderer, editorial::EditorialRenderer,
    fluid::FluidRenderer, focus::FocusRenderer, kinetic::KineticRenderer,
    vinyl_ribbon::VinylRibbonRenderer,
};

/// 渲染给 `LyricsEngine` 的单帧上下文（逻辑 DIP 坐标）。
pub struct LyricsFrameInput<'a> {
    pub width: f32,
    pub height: f32,
    pub style: &'a str,
    pub render_mode: &'a str,
    pub align: &'a str,
    pub font_size: f32,
    pub opacity: f32,
    pub show_translation: bool,
    pub light_mode: bool,
    pub accent_rgb: Option<[u8; 3]>,
    pub lit_color_rgb: Option<[u8; 3]>,
    pub dim_color_rgb: Option<[u8; 3]>,
    pub artwork: Option<&'a Arc<ArtworkBitmap>>,
    pub lyrics: Option<&'a SharedLyrics>,
    pub pos_secs: f32,
    pub duration_secs: Option<f32>,
    pub is_playing: bool,
    pub dt_secs: f32,
    pub elapsed_secs: f32,
    pub hover_point: Option<[f32; 2]>,
}

/// 可点击跳转播放（Seek）的单行歌词热区（逻辑 DIP）。
#[derive(Clone, Copy, Debug)]
pub struct LyricLineHit {
    pub rect: D2D_RECT_F,
    pub target_secs: f64,
}

impl LyricLineHit {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.rect.left && x <= self.rect.right && y >= self.rect.top && y <= self.rect.bottom
    }
}

#[derive(Default, Debug)]
pub struct LyricsFrameOutput {
    pub hits: Vec<LyricLineHit>,
    pub animating: bool,
}

/// 切歌过渡动画时长（秒）。
const TRACK_FADE_SECS: f32 = 0.28;

/// 桌面歌词原生渲染引擎（载体 A 与载体 B 共用内核）。
pub struct LyricsEngine {
    dual: DualRenderer,
    focus: FocusRenderer,
    fluid: FluidRenderer,
    kinetic: KineticRenderer,
    editorial: EditorialRenderer,
    vinyl_ribbon: VinylRibbonRenderer,
    cinema: CinemaRenderer,
    editions: editions::CardEffects,
    last_track: Option<(String, String)>,
    track_fade: f32,
}

impl Default for LyricsEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl LyricsEngine {
    pub fn new() -> Self {
        Self {
            dual: DualRenderer::default(),
            focus: FocusRenderer::default(),
            fluid: FluidRenderer::default(),
            kinetic: KineticRenderer::default(),
            editorial: EditorialRenderer::default(),
            vinyl_ribbon: VinylRibbonRenderer::default(),
            cinema: CinemaRenderer::default(),
            editions: editions::CardEffects::default(),
            last_track: None,
            track_fade: 1.0,
        }
    }

    /// 触发一次淡入上滑过渡（供桌面歌词从智能休眠唤醒重新建窗时调用）。
    pub fn trigger_fade_in(&mut self) {
        self.track_fade = 0.0;
    }

    /// 更新切歌过渡状态，返回当前 `(opacity_scale, y_offset_dip, animating)`。
    pub(crate) fn step_track_transition(
        &mut self,
        track_key: Option<(String, String)>,
        dt_secs: f32,
    ) -> (f32, f32, bool) {
        if let Some(key) = track_key {
            if let Some(prev) = &self.last_track {
                if *prev != key {
                    self.track_fade = 0.0;
                    self.last_track = Some(key);
                }
            } else {
                self.last_track = Some(key);
            }
        }
        if self.track_fade < 1.0 {
            let dt = dt_secs.clamp(0.0, 0.05);
            self.track_fade = (self.track_fade + dt / TRACK_FADE_SECS).min(1.0);
        }
        let eased = 1.0 - (1.0 - self.track_fade).powi(3);
        let y_offset = (1.0 - eased) * 10.0;
        let animating = self.track_fade < 1.0;
        (eased, y_offset, animating)
    }

    pub fn draw(
        &mut self,
        canvas: &Canvas<'_>,
        input: &LyricsFrameInput<'_>,
    ) -> Result<LyricsFrameOutput> {
        let mut out = LyricsFrameOutput::default();
        if input.width <= 1.0 || input.height <= 1.0 || input.lyrics.is_none() {
            return Ok(out);
        }
        let track_key = input
            .lyrics
            .map(|l| (l.title.clone(), l.artist.clone()));
        let (fade_scale, y_offset, track_animating) =
            self.step_track_transition(track_key, input.dt_secs);
        let effective = LyricsFrameInput {
            opacity: (input.opacity * fade_scale).clamp(0.0, 1.0),
            ..*input
        };
        let renderer: &mut dyn LyricStyleRenderer = match effective.style {
            "dual" => &mut self.dual,
            "focus" => &mut self.focus,
            "kinetic" => &mut self.kinetic,
            "editorial" => &mut self.editorial,
            "vinyl_ribbon" => &mut self.vinyl_ribbon,
            "cinema" => &mut self.cinema,
            "spotlight" | "typewriter" | "staircase" => &mut self.editions,
            _ => &mut self.fluid,
        };
        if y_offset.abs() > 0.01 {
            canvas.with_translation(0.0, y_offset, || {
                renderer.draw(canvas, &effective, &mut out)
            })?;
            for hit in &mut out.hits {
                hit.rect.top += y_offset;
                hit.rect.bottom += y_offset;
            }
        } else {
            renderer.draw(canvas, &effective, &mut out)?;
        }
        if !input.lyrics.is_some_and(SharedLyrics::is_synced) {
            out.hits.clear();
        }
        if track_animating {
            out.animating = true;
        }
        Ok(out)
    }
}

/// 绘制解锁布局态 / Alt 临时解锁态的编辑框（对齐桌面频谱 `draw_drag_frame`）。
pub fn draw_drag_frame(
    canvas: &Canvas<'_>,
    width: f32,
    height: f32,
    alt_temp: bool,
) -> Result<()> {
    if width < 10.0 || height < 10.0 {
        return Ok(());
    }
    let pill = |left: f32, top: f32, right: f32, bottom: f32| D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left,
            top,
            right,
            bottom,
        },
        radiusX: ((bottom - top) * 0.5).max(0.0),
        radiusY: ((bottom - top) * 0.5).max(0.0),
    };
    let (stroke_color, handle_color) = if alt_temp {
        (
            D2D1_COLOR_F {
                r: 0.99,
                g: 0.75,
                b: 0.25,
                a: 0.78,
            },
            D2D1_COLOR_F {
                r: 0.99,
                g: 0.75,
                b: 0.25,
                a: 0.92,
            },
        )
    } else {
        (
            D2D1_COLOR_F {
                r: 0.65,
                g: 0.84,
                b: 1.0,
                a: 0.62,
            },
            D2D1_COLOR_F {
                r: 0.65,
                g: 0.84,
                b: 1.0,
                a: 0.9,
            },
        )
    };
    let fill = D2D1_COLOR_F {
        r: 0.08,
        g: 0.12,
        b: 0.17,
        a: 0.18,
    };
    let mut frame = pill(1.0, 1.0, width - 1.0, height - 1.0);
    frame.radiusX = 8.0;
    frame.radiusY = 8.0;
    canvas.solid_round_rect(frame, fill)?;
    canvas.stroke_round_rect(frame, stroke_color, 1.0)?;

    if width >= 100.0 && height >= 40.0 {
        let half_w = if alt_temp { 48.0 } else { 44.0 };
        let label = pill(width / 2.0 - half_w, 9.0, width / 2.0 + half_w, 31.0);
        canvas.solid_round_rect(
            label,
            D2D1_COLOR_F {
                r: 0.08,
                g: 0.12,
                b: 0.17,
                a: 0.8,
            },
        )?;
        let text = if alt_temp {
            "Alt 临时解锁".to_string()
        } else {
            format!("{width:.0} × {height:.0}")
        };
        canvas.label_regular(
            &text,
            label.rect,
            12.0,
            if alt_temp {
                D2D1_COLOR_F {
                    r: 0.99,
                    g: 0.84,
                    b: 0.45,
                    a: 1.0,
                }
            } else {
                D2D1_COLOR_F {
                    r: 0.9,
                    g: 0.96,
                    b: 1.0,
                    a: 1.0,
                }
            },
        )?;
    }

    // 4 个角点 + 4 条边中点缩放手柄
    for x in [4.0, width - 4.0] {
        for y in [4.0, height - 4.0] {
            canvas.solid_round_rect(pill(x - 2.5, y - 2.5, x + 2.5, y + 2.5), handle_color)?;
        }
    }
    for x in [4.0, width - 4.0] {
        canvas.solid_round_rect(
            pill(x - 1.5, height / 2.0 - 8.0, x + 1.5, height / 2.0 + 8.0),
            handle_color,
        )?;
    }
    for y in [4.0, height - 4.0] {
        canvas.solid_round_rect(
            pill(width / 2.0 - 8.0, y - 1.5, width / 2.0 + 8.0, y + 1.5),
            handle_color,
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_core::lyrics::{LyricFormat, LyricsLine, TimedSpan};
    use spring::StaggeredSpring;
    use tokenize::{compute_sweep_progress, estimate_token_weights};

    #[test]
    fn tokenizer_handles_cjk_english_and_timed_spans() {
        let cjk = estimate_token_weights("星轨微光");
        assert_eq!(cjk.len(), 4);
        assert!((cjk.last().unwrap().end - 1.0).abs() < 0.001);

        let en = estimate_token_weights("hello world");
        assert_eq!(en.len(), 3);

        let line = LyricsLine {
            t: 1.0,
            text: "星轨".into(),
            spans: vec![
                TimedSpan {
                    from: 0,
                    to: 3,
                    start_ms: 1000,
                    end_ms: 1500,
                },
                TimedSpan {
                    from: 3,
                    to: 6,
                    start_ms: 1500,
                    end_ms: 2500,
                },
            ],
            translation: None,
            bg_vocal: None,
            bg_spans: Vec::new(),
            is_duet: false,
            is_interlude: false,
        };
        assert_eq!(compute_sweep_progress(&line, "lrc", 1.25, 0.25), None);
        assert_eq!(compute_sweep_progress(&line, "yrc", 0.5, 0.0), Some(0.0));
        let mid = compute_sweep_progress(&line, "yrc", 1.25, 0.2).unwrap();
        assert!((mid - 0.25).abs() < 0.01);
        let second = compute_sweep_progress(&line, "yrc", 2.0, 0.7).unwrap();
        assert!((second - 0.75).abs() < 0.01);
        assert_eq!(compute_sweep_progress(&line, "yrc", 3.0, 1.0), Some(1.0));
    }

    #[test]
    fn staggered_spring_delays_and_settles() {
        let mut s = StaggeredSpring::new(0.0);
        s.set_target(100.0, 3);
        assert!(s.step(0.05));
        assert_eq!(s.value, 0.0);
        for _ in 0..80 {
            s.step(0.016);
        }
        assert!(s.is_settled());
        assert!((s.value - 100.0).abs() < 0.25);
    }

    #[test]
    fn line_hit_contains_checks_bounds() {
        let hit = LyricLineHit {
            rect: D2D_RECT_F {
                left: 10.0,
                top: 20.0,
                right: 200.0,
                bottom: 50.0,
            },
            target_secs: 12.5,
        };
        assert!(hit.contains(50.0, 30.0));
        assert!(!hit.contains(5.0, 30.0));
        assert!(!hit.contains(50.0, 60.0));

        let shared = SharedLyrics {
            title: "t".into(),
            artist: "a".into(),
            format: LyricFormat::LineSynced,
            lines: vec![],
        };
        assert_eq!(shared.active_index_at(1.0), None);
    }

    #[test]
    fn custom_dual_state_colors_override_palette() {
        let input = LyricsFrameInput {
            width: 400.0,
            height: 120.0,
            style: "dual",
            render_mode: "yrc",
            align: "left",
            font_size: 22.0,
            opacity: 1.0,
            show_translation: true,
            light_mode: false,
            accent_rgb: None,
            lit_color_rgb: Some([255, 128, 0]),
            dim_color_rgb: Some([100, 150, 200]),
            artwork: None,
            lyrics: None,
            pos_secs: 0.0,
            duration_secs: None,
            is_playing: false,
            dt_secs: 0.016,
            elapsed_secs: 0.0,
            hover_point: None,
        };
        let p = styles::LyricPalette::resolve_for(&input);
        assert!((p.lit.r - 1.0).abs() < 0.01);
        assert!((p.lit.g - 128.0 / 255.0).abs() < 0.01);
        assert!((p.lit.b - 0.0).abs() < 0.01);
        assert!((p.dim.r - 100.0 / 255.0).abs() < 0.01);
        assert!((p.dim.g - 150.0 / 255.0).abs() < 0.01);
        assert!((p.dim.b - 200.0 / 255.0).abs() < 0.01);
    }

    #[test]
    fn track_transition_triggers_on_song_change_and_settles() {
        let mut engine = LyricsEngine::new();
        let (op0, y0, anim0) = engine.step_track_transition(Some(("A".into(), "1".into())), 0.016);
        assert!(!anim0 && (op0 - 1.0).abs() < 0.001 && y0.abs() < 0.001);

        let (op1, y1, anim1) = engine.step_track_transition(Some(("B".into(), "2".into())), 0.05);
        assert!(anim1 && op1 < 1.0 && y1 > 0.0);

        for _ in 0..10 {
            engine.step_track_transition(Some(("B".into(), "2".into())), 0.05);
        }
        let (op2, y2, anim2) = engine.step_track_transition(Some(("B".into(), "2".into())), 0.05);
        assert!(!anim2 && (op2 - 1.0).abs() < 0.001 && y2.abs() < 0.001);
    }

    #[test]
    fn bilingual_seek_and_long_lines_render_in_all_styles() -> Result<()> {
        let surface = lumi_render::offscreen::OffscreenSurface::new(324, 210)?;
        let mut pixels = vec![0u8; 324 * 210 * 4];
        let lyrics = SharedLyrics {
            title: "排版测试".into(),
            format: LyricFormat::LineSynced,
            lines: (0..100)
                .map(|i| LyricsLine {
                    t: i as f32 * 4.0,
                    text: format!("第 {i} 行 · Lumi 测试中英文 mixed widths 0123456789 末尾"),
                    translation: Some(format!("Line {i} · translation")),
                    spans: vec![],
                    bg_vocal: None,
                    bg_spans: Vec::new(),
                    is_duet: false,
                    is_interlude: false,
                })
                .collect(),
            ..Default::default()
        };
        // 可选压力模式复用同一离屏设备，固定输入方便对比排版缓存前后的开销。
        let stress = std::env::var_os("LUMI_LYRICS_STRESS").is_some();
        let started = std::time::Instant::now();
        for style in lumi_core::config::DesktopLyrics::STYLES {
            let mut engine = LyricsEngine::new();
            for position in
                [0.0, 301.0, 303.95]
                    .into_iter()
                    .cycle()
                    .take(if stress { 150 } else { 3 })
            {
                let input = LyricsFrameInput {
                    width: 324.0,
                    height: 210.0,
                    style,
                    render_mode: "yrc",
                    align: "left",
                    font_size: 22.0,
                    opacity: 1.0,
                    show_translation: true,
                    light_mode: false,
                    accent_rgb: None,
                    lit_color_rgb: None,
                    dim_color_rgb: None,
                    artwork: None,
                    lyrics: Some(&lyrics),
                    pos_secs: position,
                    duration_secs: None,
                    is_playing: true,
                    dt_secs: 0.016,
                    elapsed_secs: 0.0,
                    hover_point: None,
                };
                let mut output = LyricsFrameOutput::default();
                surface.draw_rgba(96, &mut pixels, |canvas| {
                    output = engine.draw(canvas, &input)?;
                    Ok(())
                })?;
                assert!(pixels.chunks_exact(4).any(|p| p[3] > 0), "{style}");
                if style == "vinyl_ribbon" {
                    assert!(output.hits.is_empty());
                }
                if style == "fluid" && position >= 301.0 {
                    assert!(output.hits.iter().any(|hit| hit.target_secs == 300.0));
                    assert!(
                        output
                            .hits
                            .windows(2)
                            .all(|w| w[0].rect.bottom <= w[1].rect.top)
                    );
                }
            }
        }
        if stress {
            eprintln!("lyrics 1050 frames: {:?}", started.elapsed());
        }
        Ok(())
    }

    /// 卡片专属效果：打字机 / 聚光词 / 阶梯，覆盖双语、间奏和无时间轴歌词。
    #[test]
    fn card_effects_render_synced_interlude_and_plain() -> Result<()> {
        let surface = lumi_render::offscreen::OffscreenSurface::new(240, 120)?;
        let mut pixels = vec![0u8; 240 * 120 * 4];
        let line = |t: f32, text: &str, interlude: bool| LyricsLine {
            t,
            text: text.into(),
            translation: Some("Starlight in my pocket".into()),
            spans: vec![],
            bg_vocal: None,
            bg_spans: Vec::new(),
            is_duet: false,
            is_interlude: interlude,
        };
        for format in [LyricFormat::LineSynced, LyricFormat::Plain] {
            let lyrics = SharedLyrics {
                format,
                lines: vec![
                    line(0.0, "晚风绕过了站台 mixed widths 很长很长的一句歌词", false),
                    line(4.0, "", true),
                    line(8.0, "把星光藏进口袋", false),
                ],
                ..Default::default()
            };
            for style in ["typewriter", "spotlight", "staircase"] {
                let mut engine = LyricsEngine::new();
                for pos in [1.5, 5.0, 9.0] {
                    let input = LyricsFrameInput {
                        width: 240.0,
                        height: 120.0,
                        style,
                        render_mode: "yrc",
                        align: "center",
                        font_size: 21.0,
                        opacity: 1.0,
                        show_translation: true,
                        light_mode: false,
                        accent_rgb: Some([122, 181, 255]),
                        lit_color_rgb: None,
                        dim_color_rgb: None,
                        artwork: None,
                        lyrics: Some(&lyrics),
                        pos_secs: pos,
                        duration_secs: Some(12.0),
                        is_playing: true,
                        dt_secs: 0.016,
                        elapsed_secs: pos,
                        hover_point: None,
                    };
                    pixels.fill(0);
                    let mut output = LyricsFrameOutput::default();
                    surface.draw_rgba(96, &mut pixels, |canvas| {
                        output = engine.draw(canvas, &input)?;
                        Ok(())
                    })?;
                    for hit in &output.hits {
                        assert!(hit.rect.right > hit.rect.left && hit.rect.bottom > hit.rect.top);
                    }
                    if format == LyricFormat::LineSynced && pos != 5.0 {
                        assert!(pixels.chunks_exact(4).any(|p| p[3] > 0), "{style} @ {pos}");
                    }
                }
            }
        }
        Ok(())
    }
}
