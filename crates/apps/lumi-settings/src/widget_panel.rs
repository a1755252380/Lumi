//! 独立轻量桌面组件属性浮窗（无需进入全屏桌面编辑模式）。
//! 点击日常桌面组件右上角齿轮时弹出在组件旁，支持拖拽移动、拖拽边缘调宽、实时保存热同步。

use std::{cell::RefCell, error::Error, path::PathBuf, rc::Rc, sync::Mutex, time::Duration};

use lumi_core::{
    config::AppConfig,
    desktop_layout::{self as layout, MATERIALS},
    display::monitors,
    event::LumiEvent,
    hot_reload,
    settings_ipc::{
        OPEN_WIDGET_PANEL, WIDGET_PANEL_MESSAGE_CLASS, WIDGET_PANEL_MUTEX, WIDGET_PANEL_TITLE,
    },
    theme,
};
use lumi_render::widgets;
use slint::{
    ComponentHandle, ModelRc, PhysicalPosition, PhysicalSize, Timer, TimerMode, VecModel, Weak,
};
use windows::{
    Win32::{
        Foundation::{
            CloseHandle, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, GetLastError, HWND, LPARAM, LRESULT,
            RECT, SetLastError, WPARAM,
        },
        System::{LibraryLoader::GetModuleHandleW, Threading::CreateMutexW},
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowW, HWND_MESSAGE, IsIconic,
            PostMessageW, RegisterClassW, RegisterWindowMessageW, SW_RESTORE, SW_SHOW,
            SetForegroundWindow, ShowWindowAsync, WINDOW_EX_STYLE, WINDOW_STYLE, WNDCLASSW,
        },
    },
    core::PCWSTR,
};

use crate::widget_edit::{self, History};
use crate::{EditorTask, WidgetPanelWindow, native};

const SHADOW_PAD_DIP: f32 = 32.0;
const MIN_CONTENT_W_DIP: f32 = 340.0;
const MAX_CONTENT_W_DIP: f32 = 560.0;
const DEFAULT_CONTENT_W_DIP: f32 = 420.0;
const DEFAULT_HEIGHT_DIP: f32 = 620.0;

struct PanelState {
    path: PathBuf,
    config: AppConfig,
    selected: usize,
    width_dip: f32,
    height_dip: f32,
    dpi: u32,
    feedback: Timer,
    debounce: Timer,
    baseline: lumi_core::config::DesktopWidgets,
    baseline_extras: widget_edit::WidgetExtras,
    history: History,
    pending: Option<std::sync::mpsc::Receiver<Result<AppConfig, String>>>,
    submitted: Option<lumi_core::config::DesktopWidgets>,
    submitted_extras: Option<widget_edit::WidgetExtras>,
    reload: bool,
    closing: bool,
    partial_date: bool,
    displays: Vec<lumi_core::display::Monitor>,
}

static PANEL_IPC_TARGET: Mutex<Option<(Weak<WidgetPanelWindow>, RcDispatch)>> = Mutex::new(None);
#[derive(Clone, Copy)]
struct RcDispatch(u32);

fn unpack_anchor(lparam: LPARAM) -> (i32, i32) {
    let bits = lparam.0 as usize;
    let x = (bits & 0xFFFF) as u16 as i16 as i32;
    let y = ((bits >> 16) & 0xFFFF) as u16 as i16 as i32;
    (x, y)
}

fn monitor_for_point(anchor: Option<(i32, i32)>) -> (RECT, u32) {
    let list = monitors();
    if let Some((x, y)) = anchor
        && let Some(m) = list
            .iter()
            .find(|m| x >= m.area.left && x < m.area.right && y >= m.area.top && y < m.area.bottom)
        {
            return (m.work, m.dpi.max(96));
        }
    if let Some(m) = list.iter().find(|m| m.primary).or_else(|| list.first()) {
        return (m.work, m.dpi.max(96));
    }
    (
        RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        },
        96,
    )
}

fn position_near_anchor(
    ui: &WidgetPanelWindow,
    anchor: Option<(i32, i32)>,
    width_dip: f32,
    height_dip: f32,
) -> (f32, f32, u32) {
    let (work, dpi) = monitor_for_point(anchor);
    let scale = dpi as f32 / 96.0;
    let max_h_dip =
        ((work.bottom - work.top) as f32 / scale - 24.0).clamp(320.0, DEFAULT_HEIGHT_DIP);
    let h_dip = height_dip.min(max_h_dip);
    let max_w_dip = ((work.right - work.left) as f32 / scale - 24.0).clamp(
        MIN_CONTENT_W_DIP + SHADOW_PAD_DIP,
        MAX_CONTENT_W_DIP + SHADOW_PAD_DIP,
    );
    let w_dip = width_dip.clamp(MIN_CONTENT_W_DIP + SHADOW_PAD_DIP, max_w_dip);

    let win_w = (w_dip * scale).round() as i32;
    let win_h = (h_dip * scale).round() as i32;

    let (x, y) = if let Some((ax, ay)) = anchor {
        let margin = (12.0 * scale).round() as i32;
        let prefer_right = ax + margin;
        let x = if prefer_right + win_w <= work.right {
            prefer_right
        } else {
            (ax - win_w - margin).clamp(work.left, (work.right - win_w).max(work.left))
        };
        let y = (ay - (12.0 * scale).round() as i32)
            .clamp(work.top, (work.bottom - win_h).max(work.top));
        (x, y)
    } else {
        (
            work.right - win_w - (16.0 * scale).round() as i32,
            work.top + (work.bottom - work.top - win_h) / 2,
        )
    };

    let win = ui.window();
    win.set_size(PhysicalSize::new(
        win_w.max(320) as u32,
        win_h.max(240) as u32,
    ));
    win.set_position(PhysicalPosition::new(x, y));
    (w_dip, h_dip, dpi)
}

impl PanelState {
    fn new(
        path: PathBuf,
        config: AppConfig,
        initial_index: usize,
        (w_dip, h_dip, dpi): (f32, f32, u32),
    ) -> Self {
        Self {
            path,
            baseline: config.widgets.clone(),
            baseline_extras: widget_edit::WidgetExtras::from_config(&config),
            history: History::default(),
            debounce: Timer::default(),
            pending: None,
            submitted: None,
            submitted_extras: None,
            reload: false,
            closing: false,
            partial_date: false,
            displays: monitors(),
            config,
            selected: initial_index.min(layout::CAPACITY - 1),
            width_dip: w_dip,
            height_dip: h_dip,
            dpi,
            feedback: Timer::default(),
        }
    }

    fn notify(&self, ui: &WidgetPanelWindow, text: &str) {
        ui.set_error_message(text.into());
        let weak = ui.as_weak();
        self.feedback.stop();
        self.feedback.start(
            TimerMode::SingleShot,
            Duration::from_millis(2600),
            move || {
                if let Some(win) = weak.upgrade() {
                    win.set_error_message(Default::default());
                }
            },
        );
    }

    fn sync_ui(&self, ui: &WidgetPanelWindow) {
        let cfg = &self.config.widgets;
        let idx = self.selected;
        if idx >= cfg.slot_count() {
            ui.set_error_message("实例已失效，请关闭面板后重试".into());
            return;
        }
        let dark = match self.config.general.settings_theme.as_str() {
            "dark" => true,
            "light" => false,
            _ => !theme::is_apps_light_theme(),
        };
        ui.set_dark(dark);
        ui.set_accent(accent_index(&self.config.general.settings_accent));
        ui.set_can_undo(self.partial_date || self.history.can_undo());
        ui.set_can_redo(self.history.can_redo());
        ui.set_screens(widget_edit::screen_labels(&self.displays));
        ui.set_target_screen(widget_edit::screen_choice(
            &self.displays,
            cfg.card(idx).monitor.as_deref(),
        ));
        let cur_extras = widget_edit::WidgetExtras::from_config(&self.config);
        ui.set_global_theme_mode(widget_edit::global_theme_index(cfg, cur_extras.auto_day_night_theme));
        ui.set_global_glass(cur_extras.glass_blur_strength as i32);
        ui.set_day_night(cur_extras.auto_day_night_theme);
        ui.set_weather_auto_ip(
            cur_extras
                .weather_location_mode
                .eq_ignore_ascii_case("auto_ip"),
        );
        ui.set_weather_city(cur_extras.weather_city.as_str().into());
        ui.set_weather_fahrenheit(
            cur_extras
                .weather_temp_unit
                .eq_ignore_ascii_case("fahrenheit"),
        );
        ui.set_weather_wind_ms(!cur_extras.weather_wind_unit.eq_ignore_ascii_case("kmh"));
        ui.set_weather_interval_idx(widget_edit::weather_interval_index(
            cur_extras.weather_refresh_interval_mins,
        ));
        ui.set_weather_aqi(cur_extras.weather_enable_aqi);
        ui.set_dev_low_threshold(cur_extras.devices_low_battery_threshold as i32);
        ui.set_dev_poll_idx(widget_edit::devices_poll_index(
            cur_extras.devices_poll_interval_secs,
        ));
        ui.set_dev_show_offline(cur_extras.devices_show_offline);
        ui.set_dev_earbuds_detail(cur_extras.devices_show_earbuds_detail);
        let kind = cfg.kind(idx);
        ui.set_selected(kind as i32);
        ui.set_card_title(cfg.slot_name(idx).into());
        ui.set_card_locked(cfg.card(idx).locked);
        ui.set_card_scale((cfg.scale(idx) * 100.0).round() as i32);
        ui.set_material(widget_edit::canonical_material_index(&cfg.card(idx).material));
        ui.set_card_theme_mode(widget_edit::theme_mode_index(cfg.card(idx).theme_mode.as_deref()));
        ui.set_card_ambient_mode(widget_edit::ambient_mode_index(cfg.card(idx).ambient));
        ui.set_material_label(
            widget_edit::material_display_label(&cfg.card(idx).material, &cfg.material).into(),
        );
        ui.set_show_glass(widget_edit::effective_shows_glass(
            &cfg.card(idx).material,
            &cfg.material,
        ));
        let card_glass_custom = cfg.card(idx).glass_intensity.is_some();
        let card_glass = cfg
            .card(idx)
            .glass_intensity
            .unwrap_or(cur_extras.glass_blur_strength)
            .min(100);
        ui.set_card_glass(card_glass as i32);
        ui.set_card_glass_custom(card_glass_custom);
        ui.set_card_glass_text(
            if card_glass_custom {
                format!("{card_glass}%")
            } else {
                format!("跟随 {card_glass}%")
            }
            .into(),
        );
        ui.set_show_opacity(widget_edit::effective_shows_opacity(
            &cfg.card(idx).material,
            &cfg.material,
        ));
        ui.set_opacity_value(cfg.card(idx).opacity as i32);
        ui.set_size_options(widget_edit::size_class_labels(kind));
        ui.set_size_index(widget_edit::active_size_class_index(cfg, idx));
        ui.set_size_dim_text(widget_edit::size_class_dim_text(cfg, idx).into());
        ui.set_variant_options(widget_edit::style_variant_labels(kind));
        ui.set_variant_index(widget_edit::active_style_variant_index(cfg, idx));
        ui.set_lyric_effects(widget_edit::lyric_effect_labels());
        ui.set_lyric_effect(widget_edit::lyric_effect_index(cfg));
        ui.set_lyric_controls(cfg.lyrics_widget_show_controls);
        ui.set_widget_hint(widget_edit::widget_hint_text(kind).into());
        ui.set_pause(cfg.fullscreen_pause);
        ui.set_ambient(cfg.ambient);
        ui.set_avoid(cfg.avoid);
        ui.set_secondary(cfg.monitor == "secondary");
        ui.set_hide_done(cfg.card(idx).hide_done);
        let cfg = cfg.projected(idx);
        ui.set_seconds(cfg.clock_show_seconds);
        ui.set_date_on(cfg.clock_show_date);
        if !self.partial_date && ui.get_event_name().as_str() != cfg.countdown_title {
            ui.set_event_name(cfg.countdown_title.as_str().into());
        }
        if !self.partial_date && ui.get_event_date().as_str() != cfg.countdown_target_date {
            ui.set_event_date(cfg.countdown_target_date.as_str().into());
        }
        if kind == 7 {
            ui.set_tasks(ModelRc::new(VecModel::from(
                cfg.todos
                    .iter()
                    .map(|t| EditorTask {
                        label: t.text.as_str().into(),
                        done: t.done,
                    })
                    .collect::<Vec<_>>(),
            )));
        }
    }

    fn schedule(&self, ui: &WidgetPanelWindow) {
        let weak = ui.as_weak();
        self.debounce.start(
            TimerMode::SingleShot,
            Duration::from_millis(120),
            move || {
                if let Some(ui) = weak.upgrade() {
                    ui.invoke_action("__flush".into(), 0);
                }
            },
        );
    }

    // 单一在途任务，写入时用户继续修改的字段在回调中重放；关闭须等最后一次保存完成。
    fn flush(&mut self, ui: &WidgetPanelWindow) {
        self.debounce.stop();
        if self.pending.is_some() {
            return;
        }
        let cur_extras = widget_edit::WidgetExtras::from_config(&self.config);
        let extras_dirty = cur_extras != self.baseline_extras;
        let draft = (self.baseline != self.config.widgets || extras_dirty)
            .then(|| self.config.widgets.clone());
        if draft.is_none() && !self.reload {
            ui.set_save_failed(false);
            if self.closing {
                self.feedback.stop();
                let _ = ui.hide();
            }
            return;
        }
        self.reload = false;
        self.submitted = draft.clone();
        self.submitted_extras = draft.as_ref().map(|_| cur_extras.clone());
        let base = self.baseline.clone();
        let base_extras = self.baseline_extras.clone();
        let path = self.path.clone();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        self.pending = Some(rx);
        let weak = ui.as_weak();
        std::thread::spawn(move || {
            let result = if let Some(draft) = draft {
                widget_edit::save_with_extras(&path, &base, &draft, &base_extras, &cur_extras)
            } else {
                AppConfig::load(&path)
            };
            let _ = tx.send(result.map_err(|err| err.to_string()));
            let _ = weak.upgrade_in_event_loop(|ui| ui.invoke_action("__result".into(), 0));
        });
    }

    fn finish(&mut self, ui: &WidgetPanelWindow) {
        let Some(rx) = self.pending.take() else {
            return;
        };
        let reloading = self.submitted.is_none();
        let submitted = self
            .submitted
            .take()
            .unwrap_or_else(|| self.baseline.clone());
        let submitted_extras = self
            .submitted_extras
            .take()
            .unwrap_or_else(|| self.baseline_extras.clone());
        let result = rx.try_recv().unwrap_or_else(|_| Err("后台任务中断".into()));
        match result {
            Ok(mut disk) => {
                let cur_extras = widget_edit::WidgetExtras::from_config(&self.config);
                let next = widget_edit::merge(&submitted, &self.config.widgets, &disk.widgets);
                if disk.widgets != submitted {
                    // 外部编辑不能被旧的撤销快照覆盖。
                    self.history = History::default();
                    // 浮窗开启期间，桌面上同一组件的移动、缩放、锁定也可从这里撤销。
                    if reloading
                        && self.config.widgets == submitted
                        && self.selected < submitted.slot_count()
                        && self.selected < disk.widgets.slot_count()
                    {
                        let mut geometry = submitted.clone();
                        let i = self.selected;
                        geometry.card_mut(i).center = disk.widgets.card(i).center;
                        geometry
                            .card_mut(i)
                            .monitor
                            .clone_from(&disk.widgets.card(i).monitor);
                        geometry.card_mut(i).locked = disk.widgets.card(i).locked;
                        geometry.card_mut(i).scale = disk.widgets.card(i).scale;
                        if i == 0 {
                            geometry.clock_scale = disk.widgets.clock_scale;
                        }
                        if geometry == disk.widgets {
                            self.history
                                .record(submitted.clone(), &geometry, "desktop", i);
                        }
                    }
                }
                let Ok(next) = next else {
                    self.baseline = submitted;
                    self.baseline_extras = submitted_extras;
                    self.failed(ui, "同一项已在其他窗口修改");
                    return;
                };
                if widget_edit::merge_extras(&submitted_extras, &cur_extras, &mut disk).is_err() {
                    self.baseline = submitted;
                    self.baseline_extras = submitted_extras;
                    self.failed(ui, "同一项已在其他窗口修改");
                    return;
                }
                self.baseline = disk.widgets.clone();
                self.baseline_extras = widget_edit::WidgetExtras::from_config(&disk);
                disk.widgets = next;
                self.config = disk;
                ui.set_save_failed(false);
                self.sync_ui(ui);
                if self.closing
                    || self.reload
                    || self.baseline != self.config.widgets
                    || self.baseline_extras != widget_edit::WidgetExtras::from_config(&self.config)
                {
                    self.flush(ui);
                }
            }
            Err(err) => self.failed(ui, &err),
        }
    }

    fn failed(&mut self, ui: &WidgetPanelWindow, err: &str) {
        self.debounce.stop();
        self.closing = false;
        ui.set_save_failed(true);
        self.notify(ui, &format!("未保存，草稿已保留：{err}"));
    }

    fn request_close(&mut self, ui: &WidgetPanelWindow) {
        if self.partial_date {
            self.notify(ui, "请补全或清空日期，再关闭。");
            return;
        }
        self.closing = true;
        self.flush(ui);
    }

    fn apply_action(&mut self, ui: &WidgetPanelWindow, action: &str, n: i32) {
        let i = self.selected;
        if i >= self.config.widgets.slot_count() {
            return;
        }
        let j = n as usize;
        let old = self.config.widgets.clone();
        let mut content = (i >= layout::COUNT
            && i < self.config.widgets.slot_count()
            && matches!(
                action,
                "clock" | "date" | "seconds" | "event" | "add" | "delete" | "done"
            ))
        .then(|| self.config.widgets.projected(i).into_owned());
        let cfg = content.as_mut().unwrap_or(&mut self.config.widgets);
        match action {
            "undo" | "redo" => {
                if self.partial_date {
                    self.partial_date = false;
                    self.sync_ui(ui);
                    return;
                }
                self.history.step(cfg, action == "redo");
                self.sync_ui(ui);
                self.schedule(ui);
                return;
            }
            "screen" if !cfg.card(i).locked && j <= self.displays.len() => {
                let now = monitors();
                if !now
                    .iter()
                    .map(|m| &m.name)
                    .eq(self.displays.iter().map(|m| &m.name))
                {
                    self.displays = now;
                    self.sync_ui(ui);
                    self.notify(ui, "显示器已变化，请重新选择。");
                    return;
                }
                cfg.card_mut(i).monitor = j.checked_sub(1).map(|k| self.displays[k].name.clone());
            }
            "material" if j < MATERIALS.len() => cfg.card_mut(i).material = MATERIALS[j].into(),
            "card-theme" => {
                cfg.card_mut(i).theme_mode = widget_edit::theme_mode_key(n).map(str::to_owned);
            }
            "card-ambient" => {
                cfg.card_mut(i).ambient = widget_edit::ambient_mode_value(n);
            }
            "global-theme" => {
                cfg.theme_mode = widget_edit::global_theme_key(n).into();
            }
            "card-glass" => cfg.card_mut(i).glass_intensity = Some(n.clamp(0, 100) as u32),
            "glass-reset" => cfg.card_mut(i).glass_intensity = None,
            "global-glass" => {
                self.config.aesthetics.glass_blur_strength = n.clamp(0, 100) as u32;
                self.sync_ui(ui);
                self.schedule(ui);
                return;
            }
            "day-night" => {
                self.config.aesthetics.auto_day_night_theme = n != 0;
                self.sync_ui(ui);
                self.schedule(ui);
                return;
            }
            "weather-loc" => {
                self.config.weather.location_mode =
                    if n == 0 { "auto_ip" } else { "manual" }.into();
                self.sync_ui(ui);
                self.schedule(ui);
                return;
            }
            "weather-temp" => {
                self.config.weather.temp_unit =
                    if n == 1 { "fahrenheit" } else { "celsius" }.into();
                self.sync_ui(ui);
                self.schedule(ui);
                return;
            }
            "weather-wind" => {
                self.config.weather.wind_unit = if n == 1 { "ms" } else { "kmh" }.into();
                self.sync_ui(ui);
                self.schedule(ui);
                return;
            }
            "weather-interval" => {
                self.config.weather.refresh_interval_mins =
                    widget_edit::weather_interval_value(j);
                self.sync_ui(ui);
                self.schedule(ui);
                return;
            }
            "weather-aqi" => {
                self.config.weather.enable_aqi = n != 0;
                self.sync_ui(ui);
                self.schedule(ui);
                return;
            }
            "dev-low" => {
                self.config.devices.low_battery_threshold = n.clamp(10, 50) as u32;
                self.sync_ui(ui);
                self.schedule(ui);
                return;
            }
            "dev-poll" => {
                self.config.devices.poll_interval_secs = widget_edit::devices_poll_value(j);
                self.sync_ui(ui);
                self.schedule(ui);
                return;
            }
            "dev-offline" => {
                self.config.devices.show_offline_devices = n != 0;
                self.sync_ui(ui);
                self.schedule(ui);
                return;
            }
            "dev-earbuds" => {
                self.config.devices.show_earbuds_detail = n != 0;
                self.sync_ui(ui);
                self.schedule(ui);
                return;
            }
            "hide-widget" => {
                cfg.set_slot(i, false);
                self.history.record(old, &self.config.widgets, action, i);
                self.request_close(ui);
                return;
            }
            "size-class" => {
                if !widget_edit::apply_size_class(cfg, i, j) {
                    return;
                }
            }
            "lyric-effect" | "lyric-controls" => {
                if !widget_edit::apply_lyric_option(cfg, i, action, j) {
                    return;
                }
            }
            "variant" => {
                if !widget_edit::apply_style_variant(cfg, i, j) {
                    return;
                }
            }
            "opacity" => cfg.card_mut(i).opacity = n.clamp(10, 100) as u32,
            "lock" => cfg.card_mut(i).locked = !cfg.card(i).locked,
            "anchor" if !cfg.card(i).locked => {
                if n < 0 {
                    cfg.card_mut(i).center = None;
                    cfg.card_mut(i).monitor = None;
                    let d = lumi_core::config::DesktopWidgets::default();
                    match i {
                        0 => (cfg.clock_x_pct, cfg.clock_y_pct) = (d.clock_x_pct, d.clock_y_pct),
                        1 => {
                            (cfg.lyric_card_x_pct, cfg.lyric_card_y_pct) =
                                (d.lyric_card_x_pct, d.lyric_card_y_pct)
                        }
                        2 => {
                            (cfg.system_ring_x_pct, cfg.system_ring_y_pct) =
                                (d.system_ring_x_pct, d.system_ring_y_pct)
                        }
                        3 => {
                            (cfg.countdown_x_pct, cfg.countdown_y_pct) =
                                (d.countdown_x_pct, d.countdown_y_pct)
                        }
                        _ => {}
                    }
                } else if n < 9 {
                    cfg.card_mut(i).center = Some([n % 3 * 5000, n / 3 * 5000]);
                }
            }
            "clock" if j < 5 => {
                cfg.clock_style =
                    ["minimal_typo", "flip_card", "glass_pill", "modern", "serif"][j].into();
                if cfg.kind(i) == 0 {
                    cfg.card_mut(i).style_variant = None;
                }
            }
            "seconds" => cfg.clock_show_seconds = n != 0,
            "date" => cfg.clock_show_date = n != 0,
            "hide" => cfg.card_mut(i).hide_done = n != 0,
            "event" => {
                let date = ui.get_event_date().trim().to_string();
                self.partial_date = !date.is_empty() && widgets::days_until(&date).is_none();
                if self.partial_date {
                    ui.set_can_undo(true);
                    if n == 1 {
                        self.notify(ui, "请输入有效日期，例如 2027-01-01。");
                    }
                    return;
                }
                cfg.countdown_title = ui.get_event_name().to_string();
                cfg.countdown_target_date = date;
            }
            "add" => {
                let text = ui.get_task_text().trim().to_string();
                if text.is_empty() || text.chars().count() > 100 || cfg.todos.len() >= 100 {
                    self.notify(ui, "待办限 1–100 字，最多 100 项。");
                    return;
                }
                cfg.todos.push(layout::Todo { text, done: false, ..Default::default() });
                ui.set_task_text(Default::default());
            }
            "done" if j < cfg.todos.len() => cfg.todos[j].done = !cfg.todos[j].done,
            "delete" if j < cfg.todos.len() => {
                cfg.todos.remove(j);
            }
            "open-chat" => {
                std::thread::spawn(|| {
                    let _ = native::open_chat();
                });
                return;
            }
            "monitor" => cfg.monitor = if n == 1 { "secondary" } else { "primary" }.into(),
            "pause" => cfg.fullscreen_pause = n != 0,
            "avoid" => cfg.avoid = n != 0,
            "ambient" => cfg.ambient = n != 0,
            _ => return,
        }

        if let Some(src) = content {
            self.config.widgets.set_content(i, &src);
        }
        self.history.record(old, &self.config.widgets, action, i);
        self.sync_ui(ui);
        self.schedule(ui);
    }

    fn apply_resize(&mut self, ui: &WidgetPanelWindow, scale: i32) {
        let i = self.selected;
        if i >= self.config.widgets.slot_count() {
            return;
        }
        if self.config.widgets.card(i).locked {
            return;
        }
        let old = self.config.widgets.clone();
        let value = if (97..=103).contains(&scale) {
            100
        } else {
            scale.clamp(60, 180) as u32
        };
        if i == 0 {
            self.config.widgets.clock_scale = value;
        } else {
            self.config.widgets.card_mut(i).scale = value;
        }
        self.history.record(old, &self.config.widgets, "resize", i);
        self.sync_ui(ui);
        self.schedule(ui);
    }
}

fn accent_index(color: &str) -> i32 {
    match color {
        "blue" => 1,
        "mint" | "emerald" => 2,
        "amber" | "orange" => 3,
        "rose" | "pink" => 4,
        _ => 0,
    }
}

struct PanelMessageWindow(HWND);
impl Drop for PanelMessageWindow {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            unsafe {
                let _ = DestroyWindow(self.0);
            }
        }
        if let Ok(mut guard) = PANEL_IPC_TARGET.lock() {
            *guard = None;
        }
    }
}

type PendingSwitchState = Option<(usize, Option<(i32, i32)>)>;
static PENDING_SWITCH: Mutex<PendingSwitchState> = Mutex::new(None);

unsafe extern "system" fn panel_ipc_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if let Ok(guard) = PANEL_IPC_TARGET.lock()
        && let Some((weak, RcDispatch(open_msg))) = guard.as_ref()
        && *open_msg != 0
        && msg == *open_msg
    {
        let idx = wparam.0.min(layout::CAPACITY - 1);
        let anchor = unpack_anchor(lparam);
        if let Ok(mut slot) = PENDING_SWITCH.lock() {
            *slot = Some((idx, Some(anchor)));
        }
        let weak = weak.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak.upgrade() {
                ui.invoke_action("__ipc_switch".into(), idx as i32);
            }
        });
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn create_ipc_window(weak: Weak<WidgetPanelWindow>) -> Option<PanelMessageWindow> {
    unsafe {
        let open_msg = RegisterWindowMessageW(OPEN_WIDGET_PANEL);
        if let Ok(mut guard) = PANEL_IPC_TARGET.lock() {
            *guard = Some((weak, RcDispatch(open_msg)));
        }
        let instance = GetModuleHandleW(None).ok()?.into();
        let _ = RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(panel_ipc_proc),
            hInstance: instance,
            lpszClassName: WIDGET_PANEL_MESSAGE_CLASS,
            ..Default::default()
        });
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            WIDGET_PANEL_MESSAGE_CLASS,
            PCWSTR::null(),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            None,
            instance,
            None,
        )
        .ok()?;
        Some(PanelMessageWindow(hwnd))
    }
}

fn parse_args() -> (usize, Option<(i32, i32)>) {
    let args: Vec<String> = std::env::args().collect();
    if let Some(pos) = args.iter().position(|a| a == "--widget-panel") {
        let idx = args
            .get(pos + 1)
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0)
            .min(layout::CAPACITY - 1);
        let anchor = match (
            args.get(pos + 2).and_then(|s| s.parse::<i32>().ok()),
            args.get(pos + 3).and_then(|s| s.parse::<i32>().ok()),
        ) {
            (Some(x), Some(y)) if x != 0 || y != 0 => Some((x, y)),
            _ => None,
        };
        return (idx, anchor);
    }
    (0, None)
}

pub fn run_widget_panel_singleton() {
    crate::ensure_bundled_font_loaded();
    let (index, anchor) = parse_args();
    unsafe {
        SetLastError(ERROR_SUCCESS);
        match CreateMutexW(None, false, WIDGET_PANEL_MUTEX) {
            Ok(handle) if GetLastError() != ERROR_ALREADY_EXISTS => {
                if let Err(err) = run_panel(index, anchor) {
                    eprintln!("lumi-widget-panel: {err}");
                }
                let _ = CloseHandle(handle);
            }
            Ok(handle) => {
                let _ = CloseHandle(handle);
                let (ax, ay) = anchor.unwrap_or((0, 0));
                let packed = ((ax.clamp(i16::MIN as i32, i16::MAX as i32) as i16 as u16) as usize)
                    | (((ay.clamp(i16::MIN as i32, i16::MAX as i32) as i16 as u16) as usize) << 16);
                let message = RegisterWindowMessageW(OPEN_WIDGET_PANEL);
                for _ in 0..30 {
                    if let Ok(hwnd) = FindWindowW(WIDGET_PANEL_MESSAGE_CLASS, None) {
                        let _ = PostMessageW(hwnd, message, WPARAM(index), LPARAM(packed as isize));
                        if let Ok(win) = FindWindowW(None, WIDGET_PANEL_TITLE) {
                            let _ = ShowWindowAsync(
                                win,
                                if IsIconic(win).as_bool() {
                                    SW_RESTORE
                                } else {
                                    SW_SHOW
                                },
                            );
                            let _ = SetForegroundWindow(win);
                        }
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(40));
                }
            }
            Err(err) => eprintln!("lumi-widget-panel mutex: {err}"),
        }
    }
}

fn run_panel(
    initial_index: usize,
    initial_anchor: Option<(i32, i32)>,
) -> Result<(), Box<dyn Error>> {
    let path = AppConfig::path()?;
    let config = AppConfig::initialize(&path)?;
    let ui = WidgetPanelWindow::new()?;
    ui.set_hud_dark(true);
    let (w_dip, h_dip, dpi) = position_near_anchor(
        &ui,
        initial_anchor,
        DEFAULT_CONTENT_W_DIP + SHADOW_PAD_DIP,
        DEFAULT_HEIGHT_DIP,
    );

    let state = Rc::new(RefCell::new(PanelState::new(
        path.clone(),
        config,
        initial_index,
        (w_dip, h_dip, dpi),
    )));
    state.borrow().sync_ui(&ui);

    let _ipc = create_ipc_window(ui.as_weak());

    // 监听 config.toml 热更新（例如用户在桌面上直接拖动/缩放/锁定后同步回属性浮窗）
    let weak_watch = ui.as_weak();
    let _watcher = hot_reload::watch(&path, move |event| {
        if matches!(event, LumiEvent::ConfigChanged) {
            let weak = weak_watch.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(win) = weak.upgrade() {
                    win.invoke_action("__reload".into(), 0);
                }
            });
        }
    })
    .ok();

    let st = Rc::clone(&state);
    let weak = ui.as_weak();
    ui.on_action(move |action, n| {
        let Some(win) = weak.upgrade() else { return };
        let mut s = st.borrow_mut();
        match action.as_str() {
            "__result" => s.finish(&win),
            "__flush" | "retry" => s.flush(&win),
            "discard" if s.pending.is_none() => {
                s.config.widgets = s.baseline.clone();
                s.partial_date = false;
                s.history = History::default();
                s.reload = true;
                s.sync_ui(&win);
                s.flush(&win);
            }
            "__reload" => {
                s.reload = true;
                if !win.get_save_failed() && !s.debounce.running() {
                    s.flush(&win);
                }
            }
            "__ipc_switch" => {
                if s.partial_date {
                    s.notify(&win, "请先补全或清空日期。");
                    return;
                }
                let req = PENDING_SWITCH.lock().ok().and_then(|mut g| g.take());
                let (next_idx, next_anchor) = req.unwrap_or((n.max(0) as usize, None));
                s.selected = next_idx.min(layout::CAPACITY - 1);
                s.closing = false;
                s.displays = monitors();
                s.reload = true;
                if !win.get_save_failed() {
                    s.flush(&win);
                }
                let (w, h, dpi) =
                    position_near_anchor(&win, next_anchor, s.width_dip, s.height_dip);
                s.width_dip = w;
                s.height_dip = h;
                s.dpi = dpi;
                s.sync_ui(&win);
                let _ = win.show();
            }
            other => s.apply_action(&win, other, n),
        }
    });

    let st = Rc::clone(&state);
    let weak = ui.as_weak();
    ui.on_resize_card(move |_idx, scale| {
        if let Some(win) = weak.upgrade() {
            st.borrow_mut().apply_resize(&win, scale);
        }
    });

    let st = Rc::clone(&state);
    let weak = ui.as_weak();
    ui.on_close_panel(move || {
        if let Some(win) = weak.upgrade() {
            st.borrow_mut().request_close(&win);
        }
    });
    let weak = ui.as_weak();
    ui.window().on_close_requested(move || {
        if let Some(win) = weak.upgrade() {
            win.invoke_close_panel();
        }
        slint::CloseRequestResponse::KeepWindowShown
    });

    let st = Rc::clone(&state);
    let weak = ui.as_weak();
    ui.on_move_window(move |dx_dip, dy_dip| {
        let Some(win) = weak.upgrade() else { return };
        let dpi = st.borrow().dpi.max(96) as f32;
        let scale = dpi / 96.0;
        let pos = win.window().position();
        win.window().set_position(PhysicalPosition::new(
            pos.x + (dx_dip * scale).round() as i32,
            pos.y + (dy_dip * scale).round() as i32,
        ));
    });

    let st = Rc::clone(&state);
    let weak = ui.as_weak();
    ui.on_resize_panel(move |dx_dip| {
        let Some(win) = weak.upgrade() else { return };
        let mut s = st.borrow_mut();
        let next_w = (s.width_dip + dx_dip).clamp(
            MIN_CONTENT_W_DIP + SHADOW_PAD_DIP,
            MAX_CONTENT_W_DIP + SHADOW_PAD_DIP,
        );
        if (next_w - s.width_dip).abs() < 0.5 {
            return;
        }
        s.width_dip = next_w;
        let scale = s.dpi.max(96) as f32 / 96.0;
        let cur = win.window().size();
        win.window().set_size(PhysicalSize::new(
            (next_w * scale).round().max(320.0) as u32,
            cur.height,
        ));
    });

    ui.run()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    #[test]
    fn widget_panel_date_history_and_disk_retry() {
        let _window = crate::controller::tests::test_settings_window();
        let ui = WidgetPanelWindow::new().unwrap();
        let path =
            std::env::temp_dir().join(format!("lumi-widget-panel-{}.toml", std::process::id()));
        let cfg = AppConfig::default();
        cfg.save(&path).unwrap();
        let mut s = PanelState::new(path.clone(), cfg.clone(), 3, (420., 620., 96));
        s.sync_ui(&ui);
        ui.set_event_date("2027-0".into());
        s.apply_action(&ui, "event", 0);
        assert!(ui.get_error_message().is_empty());
        assert_eq!(s.config.widgets, cfg.widgets);
        s.apply_action(&ui, "event", 1);
        assert!(!ui.get_error_message().is_empty());
        ui.set_event_date("2027-02-28".into());
        s.apply_action(&ui, "event", 0);
        assert_eq!(s.config.widgets.countdown_target_date, "2027-02-28");
        s.selected = 7;
        ui.set_task_text("临时待办".into());
        s.apply_action(&ui, "add", 0);
        s.apply_action(&ui, "delete", 0);
        s.apply_action(&ui, "undo", 0);
        assert_eq!(s.config.widgets.todos[0].text, "临时待办");
        s.selected = 0;
        s.apply_action(&ui, "material", 9);
        s.apply_action(&ui, "size-class", 2);
        s.apply_action(&ui, "variant", 2);
        s.apply_action(&ui, "card-glass", 76);
        s.apply_action(&ui, "card-theme", 1);
        s.apply_action(&ui, "global-theme", 2);
        assert_eq!(s.config.widgets.card(0).material, "paper");
        assert_eq!(s.config.widgets.card(0).glass_intensity, Some(76));
        assert_eq!(s.config.widgets.card(0).theme_mode.as_deref(), Some("light"));
        assert_eq!(s.config.widgets.theme_mode, "dark");
        s.apply_action(&ui, "weather-temp", 1);
        s.apply_action(&ui, "dev-low", 30);
        assert_eq!(s.config.weather.temp_unit, "fahrenheit");
        assert_eq!(s.config.devices.low_battery_threshold, 30);
        assert_eq!(
            s.config.widgets.card(0).size_class,
            Some(layout::WidgetSizeClass::Wide)
        );
        assert_eq!(
            s.config.widgets.card(0).style_variant.as_deref(),
            Some("swiss_analog")
        );
        assert_eq!(s.config.widgets.clock_style, "swiss_analog");
        let mut external = cfg.clone();
        external.widgets.card_mut(8).opacity = 38;
        external.save(&path).unwrap();
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        assert!(widget_edit::save(&path, &s.baseline, &s.config.widgets).is_err());
        drop(lock);
        let saved = widget_edit::save(&path, &s.baseline, &s.config.widgets).unwrap();
        assert_eq!(saved.widgets.card(8).opacity, 38);
        assert_eq!(saved.widgets.todos, s.config.widgets.todos);
        assert_eq!(AppConfig::load(&path).unwrap(), saved);
        std::fs::remove_file(path.with_extension("widgets.lock")).unwrap();
        std::fs::remove_file(path).unwrap();
    }
}
