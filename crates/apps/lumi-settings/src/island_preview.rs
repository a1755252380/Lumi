use std::{
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use lumi_core::{config::AppConfig, event::WirelessDevice, theme};
use lumi_island::{
    BubbleRequest, BubbleState, BubbleStyle, BubbleTone, DockEdge, IslandFrame, IslandHit,
    IslandMode, IslandPage, IslandState, IslandToast, SqueezeLevel, draw_bubble, draw_island,
};
use lumi_render::{canvas::BubbleTail, offscreen::OffscreenSurface};
use lumi_sdk::{SlotMode, slots::SlotPreviewSnapshot};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use windows::Win32::Foundation::RECT;

use crate::Settings;

const WIDTH: u32 = 720;
const HEIGHT: u32 = 300;
const PREVIEW_MONITOR: RECT = RECT {
    left: 12,
    top: 12,
    right: WIDTH as i32 - 12,
    bottom: HEIGHT as i32 - 12,
};

pub(crate) struct IslandPreview {
    tutorial: bool,
    state: IslandState,
    surface: Option<OffscreenSurface>,
    slot_page: bool,
    idle_preview: bool,
    devices: Vec<WirelessDevice>,
    simulated_window: bool,
    pointer: Option<(f32, f32)>,
    hover_ms: u32,
    tick: Instant,
    next_snapshot: Instant,
    snapshot: Option<mpsc::Receiver<Option<SlotPreviewSnapshot>>>,
    strip: Option<IslandFrame>,
    bubble: BubbleState,
    bubble_style: BubbleStyle,
    bubble_tail: BubbleTail,
    bubble_tone: BubbleTone,
    bubble_hover_demo: bool,
}

impl IslandPreview {
    pub fn new(config: &AppConfig, slot_page: bool) -> Self {
        let island = &config.island;
        let mut state = IslandState::new(island);
        state.blank_slot_preview = slot_page;
        if slot_page {
            state.select_page(IslandPage::Companion);
        }
        state.update_weather(sample_weather_snapshot(&config.weather));
        let now = Instant::now();
        Self {
            state,
            tutorial: false,
            surface: None,
            slot_page,
            idle_preview: true,
            devices: Vec::new(),
            simulated_window: false,
            pointer: None,
            hover_ms: island.hover_dwell_ms,
            tick: now,
            next_snapshot: now,
            snapshot: None,
            strip: None,
            bubble: BubbleState::default(),
            bubble_style: BubbleStyle::Seamless,
            bubble_tail: BubbleTail::TopLeft,
            bubble_tone: BubbleTone::Info,
            bubble_hover_demo: false,
        }
    }

    pub fn tutorial(config: &AppConfig) -> Self {
        use lumi_core::event::{BatteryReading, DeviceKind, DeviceTransport, MediaProgress, MediaSessionInfo};
        let mut preview = Self::new(config, false);
        preview.tutorial = true;
        preview.state.update_media(Some(MediaSessionInfo {
            title: "午后漫步".into(),
            artist: "微光 · 音乐示例".into(),
            ..Default::default()
        }));
        preview.state.update_progress(Some(MediaProgress {
            position_seconds: 84.0,
            duration_seconds: 198.0,
            sampled_at: Instant::now(),
        }));
        let device = |name: &str, kind, percent| WirelessDevice {
            id: name.into(), name: name.into(), kind, transport: DeviceTransport::Bluetooth,
            online: true, battery: Some(BatteryReading { percent, charging: None }),
            left: None, right: None, case: None,
        };
        preview.update_devices(&[
            device("耳机", DeviceKind::Headset, 86),
            device("鼠标", DeviceKind::Mouse, 72),
        ]);
        preview.state.select_page(IslandPage::Companion);
        preview
    }

    pub fn current_page(&self) -> IslandPage {
        self.state.current_page()
    }

    pub fn update_devices(&mut self, devices: &[WirelessDevice]) {
        if self.devices != devices {
            self.devices = devices.to_vec();
            self.state.update_wireless_devices(self.devices.clone());
        }
    }

    fn frame(&self, config: &AppConfig) -> (IslandFrame, u32) {
        let [width, height] = config.island.expanded_dimensions();
        let scale = (660.0 / (width as f32 + 50.0))
            .min(260.0 / height as f32)
            .min(1.0);
        let dpi = (96.0 * scale).floor() as u32;
        let monitor = PREVIEW_MONITOR;
        let bounds = self.state.surface_bounds(monitor, dpi);
        let mut frame = IslandFrame::new(monitor, dpi, &self.state);
        let px_to_dip = 96.0 / dpi as f32;
        frame.x += bounds.left as f32 * px_to_dip;
        frame.y += bounds.top as f32 * px_to_dip;
        (frame, dpi)
    }

    fn point(&self, dpi: u32) -> Option<(f32, f32)> {
        self.pointer.map(|(x, y)| {
            (
                x * WIDTH as f32 * 96.0 / dpi as f32,
                y * HEIGHT as f32 * 96.0 / dpi as f32,
            )
        })
    }

    fn at_dock_edge(&self, x: f32, y: f32, dpi: u32) -> bool {
        let to_dips = |pixels: i32| pixels as f32 * 96.0 / dpi as f32;
        let (mid_x, mid_y) = self.state.anchor_center_pixels(PREVIEW_MONITOR, dpi);
        let (along, distance) = match self.state.edge() {
            DockEdge::Top => (x - to_dips(mid_x), y - to_dips(PREVIEW_MONITOR.top)),
            DockEdge::Bottom => (x - to_dips(mid_x), to_dips(PREVIEW_MONITOR.bottom) - y),
            DockEdge::Left => (y - to_dips(mid_y), x - to_dips(PREVIEW_MONITOR.left)),
            DockEdge::Right => (y - to_dips(mid_y), to_dips(PREVIEW_MONITOR.right) - x),
        };
        along.abs() <= 118.0 && (0.0..=5.0).contains(&distance)
    }

    pub fn input(&mut self, config: &AppConfig, event: &str, x: f32, y: f32) {
        match event {
            "demo" if self.tutorial => {
                if self.state.mode() == IslandMode::Expanded {
                    self.state.select_panel_page((self.state.panel_page() + 1) % self.state.page_count().max(1));
                } else {
                    self.state.toggle_expand();
                }
                // 键盘用户在岛外操作时，给演示一个虚拟悬停点。
                self.pointer = Some((0.5, 0.09));
            }
            "move" => self.pointer = Some((x, y)),
            "leave" => self.pointer = None,
            "click" | "wheel-up" | "wheel-down" => {
                self.pointer = Some((x, y));
                let (frame, dpi) = self.frame(config);
                let Some((x, y)) = self.point(dpi) else {
                    return;
                };
                if event != "click" {
                    frame.slot_wheel(x, y, &mut self.state, event == "wheel-down");
                    return;
                }
                match frame.hit_test(x, y, &self.state) {
                    Some(IslandHit::ToggleExpand | IslandHit::DragHandle) => {
                        if self.slot_page {
                            self.idle_preview = !self.idle_preview;
                        } else {
                            self.state.toggle_expand();
                        }
                    }
                    Some(IslandHit::PanelPage(page)) => {
                        self.state.select_panel_page(page)
                    }
                    Some(IslandHit::WeatherTab(daily)) => {
                        self.state.weather_daily_tab = daily;
                    }
                    Some(IslandHit::WeatherPage(page)) => {
                        self.state.set_weather_page(page);
                    }
                    Some(IslandHit::PokeRobot) => self.state.trigger_poke_burst(),
                    None if !self.slot_page
                        && !frame.contains(x, y)
                        && self.state.is_click_expanded() =>
                    {
                        self.state.collapse()
                    }
                    _ => {}
                }
            }
            "toggle" => {
                if self.slot_page {
                    self.idle_preview = !self.idle_preview;
                } else {
                    self.state.toggle_expand();
                }
            }
            "slots-expanded" if self.slot_page => self.idle_preview = false,
            "slots-idle" if self.slot_page => self.idle_preview = true,
            "window" => self.simulated_window = !self.simulated_window,
            "toast" => {
                let deadline =
                    Instant::now() + Duration::from_millis(config.island.toast_duration_ms.into());
                self.state.show_toast(IslandToast {
                    title: "系统音量 78%".into(),
                    detail: String::new(),
                    expires_at: deadline,
                });
            }
            "bubble-s1" | "bubble-s2" | "bubble-s3" | "bubble-s4" | "bubble-info"
            | "bubble-success" | "bubble-warning" | "bubble-accent" | "bubble-neutral"
            | "bubble-auto" | "bubble-mirror" | "bubble-side" | "bubble-side-right" => {
                if self.state.mode() == IslandMode::Expanded {
                    self.state.collapse();
                }
                match event {
                    "bubble-s1" => {
                        self.bubble_style = BubbleStyle::SidePill;
                        self.bubble_tail = BubbleTail::SideLeft;
                    }
                    "bubble-s2" => {
                        self.bubble_style = BubbleStyle::Seamless;
                        self.bubble_tail = BubbleTail::TopLeft;
                    }
                    "bubble-s3" => {
                        self.bubble_style = BubbleStyle::LinearBar;
                        self.bubble_tail = BubbleTail::None;
                    }
                    "bubble-s4" => {
                        self.bubble_style = BubbleStyle::AirMist;
                        self.bubble_tail = BubbleTail::None;
                    }
                    "bubble-info" => self.bubble_tone = BubbleTone::Info,
                    "bubble-success" => self.bubble_tone = BubbleTone::Success,
                    "bubble-warning" => self.bubble_tone = BubbleTone::Warning,
                    "bubble-accent" => self.bubble_tone = BubbleTone::Accent,
                    "bubble-neutral" => self.bubble_tone = BubbleTone::Neutral,
                    "bubble-auto" => {
                        self.bubble_style = BubbleStyle::Seamless;
                        self.bubble_tail = BubbleTail::TopLeft;
                    }
                    "bubble-mirror" => {
                        self.bubble_style = BubbleStyle::Seamless;
                        self.bubble_tail = BubbleTail::TopRight;
                    }
                    "bubble-side" => self.bubble_tail = BubbleTail::SideLeft,
                    "bubble-side-right" => self.bubble_tail = BubbleTail::SideRight,
                    _ => {}
                }
                self.bubble_hover_demo = false;
                let mut req = BubbleRequest::companion("你好")
                    .with_tone(self.bubble_tone)
                    .with_style(self.bubble_style)
                    .with_duration_secs(3.0);
                if self.bubble_style == BubbleStyle::LinearBar {
                    req = req.with_tag("预览");
                }
                self.bubble.show(req);
            }
            "bubble-hover" => {
                if !self.bubble.is_visible() {
                    self.bubble.show(
                        BubbleRequest::companion("你好")
                            .with_tone(self.bubble_tone)
                            .with_duration_secs(3.0),
                    );
                }
                self.bubble_hover_demo = !self.bubble_hover_demo;
                self.bubble.set_hovered(self.bubble_hover_demo);
            }
            "bubble-dismiss" => {
                self.bubble_hover_demo = false;
                self.bubble.dismiss(false);
            }
            _ => {}
        }
    }

    /// 在实时预览画布上弹出指定气泡文案（用于快速预览 L2 补货池文案）。
    pub fn preview_persona(
        &mut self,
        key: &str,
        persona: &lumi_core::persona::Persona,
        text: &str,
    ) {
        let expression = persona.expression;
        use lumi_core::expressions::Expression;
        let face = match key {
            "pet_head" if expression >= 70 => Expression::Love,
            "pet_head" if expression < 50 => Expression::Shy,
            "backspace_rage" | "cpu_high" | "network_offline" => Expression::Shocked,
            "window_shake_dizzy" | "island_drag_dizzy" => Expression::Dizzy,
            "work_fatigue" => Expression::Stretch,
            _ => Expression::Happy,
        };
        let rule = persona.events.get(key);
        let face = rule.and_then(|r| r.face).map_or(face, |f| f.expression());
        let gesture = if expression < 30 || rule.is_some_and(|r| r.suppress_gesture) {
            lumi_island::GestureOverride::Suppress
        } else {
            lumi_island::GestureOverride::Auto
        };
        self.state.robot.react_with_details(
            face,
            2.4,
            lumi_island::ReactionPriority::Interactive,
            gesture,
            None,
            false,
            None,
        );
        self.show_bubble_text(text);
    }

    pub fn show_bubble_text(&mut self, text: &str) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.state.mode() == IslandMode::Expanded {
            self.state.collapse();
        }
        self.bubble_hover_demo = false;
        self.bubble.show(
            BubbleRequest::companion(trimmed)
                .with_tone(self.bubble_tone)
                .with_duration_secs(3.0),
        );
    }

    pub fn draw(&mut self, settings: &Settings, config: &AppConfig) -> windows::core::Result<()> {
        let now = Instant::now();
        let dt = (now - self.tick).min(Duration::from_millis(64));
        self.tick = now;
        // 引导只使用示例内容，不从运行中的插件读取私人数据。
        if !self.tutorial {
            self.poll_slots(now);
        }
        let island = config.island.clone();
        self.state.apply_timing(&island);
        self.state
            .apply_hover_dwell(self.hover_ms, island.hover_dwell_ms);
        self.hover_ms = island.hover_dwell_ms;
        self.state
            .set_dock(DockEdge::parse(&island.edge), &island.style);
        self.state.set_expanded_dimensions(&island);
        self.state
            .sync_monitor_settings(&island, &config.quota, &config.devices, &config.weather);
        self.state.set_light_mode(
            match island.theme_mode.as_str() {
                "light" => true,
                "dark" => false,
                _ => theme::is_apps_light_theme(),
            },
            false,
        );
        let available = self.slot_page || island.enabled;
        let edge_reveal = !self.slot_page && self.simulated_window && island.app_open_policy == "hide";
        let hover_allowed = !self.slot_page
            && (!self.simulated_window || island.app_open_policy != "click_only");
        self.state
            .set_edge_interaction(available, hover_allowed, edge_reveal);
        let covered = available
            && !self.slot_page
            && self.simulated_window
            && island.foreground_squeeze_enabled();
        let maximized = self.state.edge() != DockEdge::Top;
        let squeezed = covered && self.state.mode() != IslandMode::Expanded;
        self.state
            .sync_squeeze(covered.then_some((SqueezeLevel::Full, maximized)), &island);
        let (frame, dpi) = self.frame(config);
        let point = self.point(dpi);
        if squeezed {
            self.strip = Some(frame);
        } else if !covered {
            self.strip = None;
        }
        let inside = point.is_some_and(|(x, y)| {
            (self.state.mode() != IslandMode::Hidden && frame.contains(x, y))
                || (edge_reveal && self.at_dock_edge(x, y, dpi))
                || self
                    .strip
                    .as_ref()
                    .is_some_and(|strip| strip.contains(x, y))
        });
        if !self.slot_page {
            self.state.update_hover(
                inside,
                now,
                Duration::from_millis(island.hover_dwell_ms.into()),
            );
            self.state
                .sync_squeeze(covered.then_some((SqueezeLevel::Full, maximized)), &island);
        }
        self.state.hovered_hit = point.and_then(|(x, y)| frame.hit_test(x, y, &self.state));
        self.state.gaze =
            point
                .filter(|&(x, y)| frame.contains(x, y))
                .map_or([0.0; 2], |(x, y)| {
                    if self.state.mode() == IslandMode::Expanded
                        && self.state.current_page() == IslandPage::Companion
                    {
                        frame.companion_gaze(x, y, &self.state)
                    } else {
                        [
                            (x - frame.x) / frame.width * 2.0 - 1.0,
                            (y - frame.y) / frame.height * 2.0 - 1.0,
                        ]
                    }
                });
        self.state.expire_toast(now);
        self.state.tick_slots(now);
        if self.slot_page {
            let mode = if self.idle_preview { IslandMode::Idle } else { IslandMode::Expanded };
            if self.state.mode() != mode {
                self.state.set_mode(mode);
            }
        }
        self.state.advance_presentation(dt);
        self.state.advance(dt);
        self.bubble.advance(dt);
        if !self.bubble.is_visible() {
            self.bubble_hover_demo = false;
        }
        settings.set_island_preview_open(self.state.mode() == IslandMode::Expanded);
        settings.set_island_preview_window(self.simulated_window);
        let mut pixels = SharedPixelBuffer::<Rgba8Pixel>::new(WIDTH, HEIGHT);
        if available && self.state.mode() != IslandMode::Hidden {
            let (frame, dpi) = self.frame(config);
            if self.surface.is_none() {
                self.surface = Some(OffscreenSurface::new(WIDTH, HEIGHT)?);
            }
            if let Err(error) =
                self.surface
                    .as_ref()
                    .unwrap()
                    .draw_rgba(dpi, pixels.make_mut_bytes(), |canvas| {
                        draw_island(canvas, &frame, &self.state, &island)?;
                        if self.bubble.is_visible() {
                            let (bw, bh) = match self.bubble_style {
                                BubbleStyle::LinearBar => (240.0, 88.0),
                                BubbleStyle::AirMist => (220.0, 82.0),
                                BubbleStyle::SidePill => (180.0, 82.0),
                                BubbleStyle::Seamless => (200.0, 96.0),
                            };
                            let docked_bottom = frame.y > HEIGHT as f32 * 0.5;
                            let effective_tail = match (docked_bottom, self.bubble_tail) {
                                (true, BubbleTail::TopLeft) => BubbleTail::BottomLeft,
                                (true, BubbleTail::TopRight) => BubbleTail::BottomRight,
                                (_, tail) => tail,
                            };
                            let (ox, oy) = match self.bubble_style {
                                BubbleStyle::LinearBar | BubbleStyle::AirMist => (
                                    frame.x + frame.width * 0.5 - bw * 0.5,
                                    if docked_bottom {
                                        frame.y - bh + 6.0
                                    } else {
                                        frame.y + frame.height - 6.0
                                    },
                                ),
                                BubbleStyle::SidePill => match effective_tail {
                                    BubbleTail::SideRight => (
                                        frame.x - bw + 8.0,
                                        frame.y + frame.height * 0.5 - bh * 0.5,
                                    ),
                                    _ => (
                                        frame.x + frame.width - 8.0,
                                        frame.y + frame.height * 0.5 - bh * 0.5,
                                    ),
                                },
                                BubbleStyle::Seamless => match effective_tail {
                                    BubbleTail::SideLeft => (
                                        frame.x + frame.width - 8.0,
                                        frame.y + frame.height * 0.5 - bh * 0.5,
                                    ),
                                    BubbleTail::SideRight => (
                                        frame.x - bw + 8.0,
                                        frame.y + frame.height * 0.5 - bh * 0.5,
                                    ),
                                    BubbleTail::TopRight => (
                                        frame.x + frame.width - bw - 8.0,
                                        frame.y + frame.height - 6.0,
                                    ),
                                    BubbleTail::BottomRight => (
                                        frame.x + frame.width - bw - 8.0,
                                        frame.y - bh + 6.0,
                                    ),
                                    BubbleTail::BottomLeft => (
                                        frame.x + 6.0,
                                        frame.y - bh + 6.0,
                                    ),
                                    _ => (frame.x + 6.0, frame.y + frame.height - 6.0),
                                },
                            };
                            let font_family = (!island.font_family.eq_ignore_ascii_case("auto"))
                                .then_some(island.font_family.as_str());
                            let font_size = (island.compact_font_size_f32() + 0.5).clamp(11.5, 14.0);
                            canvas.with_translation(ox, oy, || {
                                let _ = draw_bubble(
                                    canvas,
                                    bw,
                                    bh,
                                    &self.bubble,
                                    self.bubble_style,
                                    effective_tail,
                                    self.state.light_mode,
                                    font_size,
                                    font_family,
                                )?;
                                Ok(())
                            })?;
                        }
                        Ok(())
                    })
            {
                self.surface = None;
                return Err(error);
            }
            settings.set_island_preview_image(Image::from_rgba8_premultiplied(pixels));
        } else {
            settings.set_island_preview_image(Image::default());
        }
        Ok(())
    }

    fn poll_slots(&mut self, now: Instant) {
        if let Some(receiver) = &self.snapshot {
            let result = match receiver.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Disconnected) => None,
                Err(mpsc::TryRecvError::Empty) => return,
            };
            self.snapshot = None;
            if let Some(snapshot) = result {
                let items: Vec<_> = snapshot
                    .items
                    .into_iter()
                    .filter_map(|(mut item, ttl)| {
                        if ttl == Some(0) {
                            return None;
                        }
                        item.expires = ttl.map(|ms| now + Duration::from_millis(ms));
                        Some(item)
                    })
                    .collect();
                if self.slot_page {
                    let empty_grid_cells = snapshot
                        .declarations
                        .iter()
                        .filter(|slot| slot.spec.mode == SlotMode::Grid
                            && slot.spec.template != "salary"
                            && !items.iter().any(|item| {
                                item.key.plugin_id == slot.plugin_id
                                    && item.key.address.slot_id == slot.spec.id
                            }))
                        .count();
                    self.state.slots.set_preview_empty_cells(empty_grid_cells);
                }
                self.state.replace_slots(items, now);
            } else {
                if self.slot_page {
                    self.state.slots.set_preview_empty_cells(0);
                }
                self.state.replace_slots(Vec::new(), now);
            }
        }
        if now >= self.next_snapshot {
            self.next_snapshot = now + Duration::from_secs(1);
            let (sender, receiver) = mpsc::sync_channel(1);
            self.snapshot = Some(receiver);
            thread::spawn(move || {
                let snapshot = crate::extensions::request("slots_inspect", serde_json::Value::Null)
                    .ok()
                    .and_then(|value| serde_json::from_value(value).ok());
                let _ = sender.send(snapshot);
            });
        }
    }
}

fn sample_weather_snapshot(weather: &lumi_core::config::Weather) -> lumi_core::event::WeatherSnapshot {
    use lumi_core::event::{WeatherDailySlot, WeatherForecastSlot, WeatherSnapshot};
    let city = if weather.city.trim().is_empty() {
        "深圳".to_string()
    } else {
        weather.city.clone()
    };
    WeatherSnapshot {
        city,
        latitude: weather.latitude.unwrap_or(22.5431),
        longitude: weather.longitude.unwrap_or(114.0579),
        temp_c: 26.0,
        feels_like_c: 27.0,
        condition: "晴朗".into(),
        humidity: 56,
        wind_speed_kmh: 11.0,
        wind_direction_deg: 135.0,
        uv_index: 6.2,
        aqi: Some(28),
        pm2_5: Some(12.4),
        sunrise: "06:32".into(),
        sunset: "18:14".into(),
        updated_at: "12:20".into(),
        code: 0,
        is_night: false,
        slots: vec![
            WeatherForecastSlot { hour: "现在".into(), temp_c: 26.0, code: 0, precip_prob: 0, is_night: false },
            WeatherForecastSlot { hour: "15:00".into(), temp_c: 28.0, code: 1, precip_prob: 0, is_night: false },
            WeatherForecastSlot { hour: "18:00".into(), temp_c: 25.0, code: 2, precip_prob: 10, is_night: false },
            WeatherForecastSlot { hour: "21:00".into(), temp_c: 23.0, code: 0, precip_prob: 0, is_night: true },
            WeatherForecastSlot { hour: "00:00".into(), temp_c: 22.0, code: 0, precip_prob: 0, is_night: true },
            WeatherForecastSlot { hour: "03:00".into(), temp_c: 21.0, code: 1, precip_prob: 0, is_night: true },
            WeatherForecastSlot { hour: "06:00".into(), temp_c: 22.0, code: 0, precip_prob: 0, is_night: false },
        ],
        daily: vec![
            WeatherDailySlot { day: "今天".into(), code: 0, precip_prob: 5, min_c: 21.0, max_c: 29.0, sunrise: "06:32".into(), sunset: "18:14".into(), uv_max: 6.2 },
            WeatherDailySlot { day: "明天".into(), code: 2, precip_prob: 15, min_c: 22.0, max_c: 28.0, sunrise: "06:32".into(), sunset: "18:14".into(), uv_max: 5.8 },
            WeatherDailySlot { day: "周五".into(), code: 61, precip_prob: 65, min_c: 20.0, max_c: 25.0, sunrise: "06:33".into(), sunset: "18:13".into(), uv_max: 3.1 },
            WeatherDailySlot { day: "周六".into(), code: 2, precip_prob: 20, min_c: 19.0, max_c: 26.0, sunrise: "06:33".into(), sunset: "18:13".into(), uv_max: 5.5 },
            WeatherDailySlot { day: "周日".into(), code: 0, precip_prob: 0, min_c: 20.0, max_c: 28.0, sunrise: "06:34".into(), sunset: "18:12".into(), uv_max: 6.8 },
        ],
        error: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_preview_renders_and_accepts_clicks_on_the_squeezed_strip() {
        let config = AppConfig::default();
        let mut preview = IslandPreview::new(&config, false);
        preview.state.sync_squeeze(Some((SqueezeLevel::Full, true)), &config.island);
        let (frame, dpi) = preview.frame(&config);
        let mut pixels = vec![0; (WIDTH * HEIGHT * 4) as usize];
        let surface = OffscreenSurface::new(WIDTH, HEIGHT).unwrap();
        surface
            .draw_rgba(dpi, &mut pixels, |canvas| {
                draw_island(canvas, &frame, &preview.state, &config.island)
            })
            .unwrap();
        assert!(pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0));
        assert_eq!(pixels[3], 0);

        let scale = dpi as f32 / 96.0;
        preview.input(
            &config,
            "click",
            (frame.x + frame.width / 2.0) * scale / WIDTH as f32,
            (frame.y + frame.height / 2.0) * scale / HEIGHT as f32,
        );
        assert_eq!(preview.state.mode(), IslandMode::Expanded);
        assert!(preview.state.is_click_expanded());
        preview.state.sync_squeeze(Some((SqueezeLevel::Full, true)), &config.island);
        assert_eq!(preview.state.current_size_dips().0, 96.0);
    }

    #[test]
    fn squeezed_hover_uses_the_configured_dwell_and_leave_delay() {
        let config = AppConfig::default();
        let mut preview = IslandPreview::new(&config, false);
        preview.state.set_interaction(true, true);
        preview.state.sync_squeeze(Some((SqueezeLevel::Full, true)), &config.island);
        let dwell = Duration::from_millis(config.island.hover_dwell_ms.into());
        let leave = Duration::from_millis(config.island.leave_grace_ms.into());
        let now = Instant::now();
        assert!(!preview.state.update_hover(true, now, dwell));
        assert!(preview.state.update_hover(true, now + dwell, dwell));
        assert_eq!(preview.state.mode(), IslandMode::Expanded);
        assert!(!preview.state.is_click_expanded());
        assert!(!preview.state.update_hover(false, now + dwell, dwell));
        assert!(
            preview
                .state
                .update_hover(false, now + dwell + leave, dwell)
        );
        assert_eq!(preview.state.mode(), IslandMode::Idle);
    }
}
