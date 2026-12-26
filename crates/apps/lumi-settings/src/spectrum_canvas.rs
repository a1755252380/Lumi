use lumi_core::config::Visualizer;
use lumi_render::offscreen::OffscreenSurface;
use lumi_visualizer::{VisualizerState, draw_visualizer};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

const WIDTH: u32 = 640;
const HEIGHT: u32 = 136;

pub struct SpectrumCanvas {
    source: String,
    readers: Vec<Option<lumi_audio::preview::Preview>>,
    thumbnails_ready: bool,
    bins: Option<[f32; 64]>,
    surface: Option<OffscreenSurface>,
    state: VisualizerState,
    last_time: f32,
    frame: SharedPixelBuffer<Rgba8Pixel>,
}

impl SpectrumCanvas {
    pub fn new() -> Self {
        Self {
            source: String::new(),
            readers: Vec::new(),
            thumbnails_ready: false,
            bins: None,
            surface: None,
            state: VisualizerState::default(),
            last_time: 0.0,
            frame: SharedPixelBuffer::new(WIDTH, HEIGHT),
        }
    }

    pub fn update_input(&mut self, config: &Visualizer) -> &'static str {
        use lumi_audio::preview::*;
        use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId};
        if self.source != config.source || !config.live_preview || !config.enabled {
            self.source.clone_from(&config.source);
            self.readers.clear();
        }
        let was_live = self.bins.take().is_some();
        if !config.live_preview {
            return "样式演示";
        }
        if !config.enabled {
            return "频谱已关闭 · 样式演示";
        }
        if self.readers.is_empty() {
            self.readers
                .resize_with(config.source.split(',').count(), || None);
            self.state.set_idle();
        }
        let mut status = 0;
        let mut mix = [0.0_f32; 64];
        for (reader, name) in self.readers.iter_mut().zip(config.source.split(',')) {
            if reader.is_none() {
                let mut pid = 0;
                // 仅读取宿主发布的频段，预览不重复打开音频设备。
                if let Ok(hwnd) = unsafe { FindWindowW(lumi_core::settings_ipc::HOST_CLASS, None) }
                {
                    unsafe {
                        GetWindowThreadProcessId(hwnd, Some(&mut pid));
                    }
                    *reader = Preview::open(pid, name, false);
                }
            }
            let Some((state, bars)) = reader.as_ref().and_then(Preview::read) else {
                *reader = None;
                continue;
            };
            status = status.max(state);
            if state == LIVE {
                for (out, level) in mix.iter_mut().zip(bars) {
                    *out = out.max(level);
                }
            }
        }
        match status {
            LIVE => {
                // 恢复播放时，演示曲线的余波不能进入实际频段。
                if !was_live { self.state.set_idle(); }
                self.bins = Some(mix);
                "实时频谱"
            }
            WAITING => "等待播放器 · 样式演示",
            IDLE => "等待播放 · 样式演示",
            FAILED => "采集重试中 · 样式演示",
            _ => "等待主程序 · 样式演示",
        }
    }

    // 用同一组输入绘制各款缩略图，Slint 按选中状态着色。只在进入页面时生成一次。
    pub fn thumbnails(&mut self, visualizer: &Visualizer, dark: bool) -> Option<Vec<Image>> {
        if self.thumbnails_ready {
            return None;
        }
        let surface = OffscreenSurface::new(180, 60).ok()?;
        let mut config = visualizer.clone();
        config.enabled = true;
        config.opacity = 1.;
        config.presence_scale = 1.;
        config.sensitivity = 1.25;
        config.bar_count = 24;
        let mut state = VisualizerState::default();
        let bins: [f32; 64] = std::array::from_fn(|i| 0.46 + 0.29 * (i as f32 * 0.27).sin());
        for _ in 0..10 {
            state.update_borderless(&bins, 0.1, &config);
        }
        let mut images = Vec::new();
        for style in Visualizer::SPECTRUM_STYLES {
            config.style = style.into();
            let mut frame = SharedPixelBuffer::<Rgba8Pixel>::new(180, 60);
            surface
                .draw_rgba(96, frame.make_mut_bytes(), |canvas| {
                    draw_visualizer(canvas, 180., 60., &state, &config, !dark)
                })
                .ok()?;
            images.push(Image::from_rgba8_premultiplied(frame));
        }
        self.thumbnails_ready = true;
        Some(images)
    }

    pub fn draw(
        &mut self,
        visualizer: &Visualizer,
        t: f32,
        dark: bool,
    ) -> windows::core::Result<Image> {
        let dt = (t - self.last_time).clamp(0.01, 0.1);
        self.last_time = t;
        let bins = self.bins.unwrap_or_else(|| {
            std::array::from_fn(|i| {
                let x = i as f32 / 63.;
                (0.43
                    + 0.22 * (x * 14. - t * 2.).sin()
                    + 0.14 * (x * 27. + t).cos()
                    + 0.08 * (x * 63. + t * 4.).sin())
                .max(0.)
            })
        });
        if bins.iter().all(|&b| b == 0.) {
            self.state.set_idle();
            self.frame.make_mut_bytes().fill(0);
        } else {
            let mut config = visualizer.clone();
            config.enabled = true;
            self.state.update_borderless(&bins, dt, &config);
            let surface = match &self.surface {
                Some(surface) => surface,
                None => self.surface.insert(OffscreenSurface::new(WIDTH, HEIGHT)?),
            };
            let result = surface.draw_rgba(96, self.frame.make_mut_bytes(), |canvas| {
                draw_visualizer(
                    canvas,
                    WIDTH as f32,
                    HEIGHT as f32,
                    &self.state,
                    &config,
                    !dark,
                )
            });
            if let Err(error) = result {
                self.surface = None;
                return Err(error);
            }
        }
        Ok(Image::from_rgba8_premultiplied(self.frame.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbnails_and_live_changes_are_visible() {
        let config = Visualizer::default();
        let mut canvas = SpectrumCanvas::new();
        assert_eq!(canvas.thumbnails(&config, true).unwrap().len(), 9);
        canvas.bins = Some([0.12; 64]);
        canvas.draw(&config, 0.1, true).unwrap();
        let first = canvas.frame.clone();
        canvas.bins = Some([0.86; 64]);
        canvas.draw(&config, 0.2, true).unwrap();
        assert_ne!(first.as_bytes(), canvas.frame.as_bytes());
    }

    #[test]
    fn silent_live_frame_never_plays_the_demo() {
        let mut canvas = SpectrumCanvas::new();
        let config = Visualizer::default();
        canvas.bins = Some([0.0; 64]);
        canvas.draw(&config, 1.0, true).unwrap();
        assert!(canvas.frame.as_bytes().iter().all(|&byte| byte == 0));
        canvas.bins = Some([0.45; 64]);
        canvas.draw(&config, 1.0, true).unwrap();
        assert!(canvas.frame.as_bytes().iter().any(|&byte| byte != 0));
    }

    #[test]
    fn each_style_draws_a_distinct_visible_preview() {
        let mut frames = std::collections::HashSet::new();
        for style in Visualizer::SPECTRUM_STYLES {
            let mut canvas = SpectrumCanvas::new();
            let visualizer = Visualizer {
                style: style.into(),
                ..Default::default()
            };
            canvas.draw(&visualizer, 1.0, true).unwrap();
            assert!(
                canvas
                    .frame
                    .as_bytes()
                    .as_chunks::<4>().0.iter()
                    .any(|pixel| pixel[3] != 0),
                "{style}"
            );
            assert!(
                frames.insert(canvas.frame.as_bytes().to_vec()),
                "duplicate preview for {style}"
            );
        }
    }

    #[test]
    fn mirror_previews_draw_both_halves_in_the_selected_color() {
        let mut canvas = SpectrumCanvas::new();
        let middle = (WIDTH * HEIGHT / 2 * 4) as usize;
        for style in ["aurora_mirror", "symphony_wings", "mirrored_strings"] {
            let visualizer = Visualizer {
                style: style.into(),
                color_rgb: Some([0, 255, 0]),
                ..Default::default()
            };
            canvas.draw(&visualizer, 0.5, true).unwrap();
            let (top, bottom) = canvas.frame.as_bytes().split_at(middle);
            for half in [top, bottom] {
                assert!(
                    half.as_chunks::<4>().0.iter()
                        .any(|pixel| pixel[1] > 0 && pixel[3] > 0),
                    "{style}"
                );
                assert!(
                    half.as_chunks::<4>().0.iter()
                        .all(|pixel| pixel[1] >= pixel[0] && pixel[1] >= pixel[2]),
                    "{style}"
                );
            }
        }
    }
}
