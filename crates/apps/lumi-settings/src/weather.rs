use std::{
    cell::RefCell,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::Duration,
};

use lumi_core::config::Weather;
use lumi_weather::{CityItem, HOT_CITIES, OpenMeteoClient, format_temp};
use serde_json::json;
use slint::{ComponentHandle, Model, ModelRc, Timer, TimerMode, VecModel};

use crate::{Settings, SettingsCenter, WeatherCityOption};

type RefreshPayload = Result<(f32, String, String, String), String>;

pub(crate) struct WeatherSettings {
    search_timer: Timer,
    refresh_timer: Timer,
    relocate_timer: Timer,
    search_generation: Arc<AtomicU64>,
    last_temp_c: RefCell<Option<f32>>,
    last_condition: RefCell<String>,
    last_updated: RefCell<String>,
    auto_ip_label: RefCell<String>,
}

impl Default for WeatherSettings {
    fn default() -> Self {
        Self {
            search_timer: Timer::default(),
            refresh_timer: Timer::default(),
            relocate_timer: Timer::default(),
            search_generation: Arc::new(AtomicU64::new(0)),
            last_temp_c: RefCell::new(None),
            last_condition: RefCell::new(String::new()),
            last_updated: RefCell::new(String::new()),
            auto_ip_label: RefCell::new("深圳 · 广东省 · 中国".to_string()),
        }
    }
}

impl WeatherSettings {
    pub(crate) fn sync(&self, ui: &SettingsCenter, weather: &Weather) {
        let settings = ui.global::<Settings>();
        settings.set_weather_enabled(weather.enabled);
        settings.set_weather_show_island(weather.show_in_island);
        settings.set_weather_location_mode(if weather.is_auto_ip() { 1 } else { 0 });

        let city_name = if weather.city.trim().is_empty() {
            "深圳"
        } else {
            weather.city.trim()
        };
        settings.set_weather_city_name(city_name.into());
        settings.set_weather_city_region(weather.region_label().into());

        let lat = weather.latitude.unwrap_or(22.5431);
        let lon = weather.longitude.unwrap_or(114.0579);
        let tz = if weather.timezone.trim().is_empty() {
            "Asia/Shanghai"
        } else {
            weather.timezone.trim()
        };
        settings.set_weather_coords_label(
            format!("经纬度：{lat:.4}, {lon:.4} · 时区：{tz}").into(),
        );
        settings.set_weather_auto_city_label(self.auto_ip_label.borrow().as_str().into());
        settings.set_weather_refresh_mins(weather.refresh_interval_mins.clamp(15, 120) as i32);
        settings.set_weather_enable_aqi(weather.enable_aqi);
        settings.set_weather_temp_unit(if weather.uses_fahrenheit() { 1 } else { 0 });
        settings.set_weather_wind_unit(if weather.uses_kmh() { 1 } else { 0 });

        self.sync_status_line(&settings, weather);
        settings.set_weather_config_json(build_config_json(weather).into());

        // 若尚未填充热门城市列表，初始化默认热门城市
        if settings.get_weather_local_cities().row_count() == 0 {
            self.populate_local_cities(&settings, "", weather);
        }
    }

    fn sync_status_line(&self, settings: &Settings<'_>, weather: &Weather) {
        let city = if weather.city.trim().is_empty() {
            "深圳"
        } else {
            weather.city.trim()
        };
        if let Some(temp_c) = *self.last_temp_c.borrow() {
            let fahr = weather.uses_fahrenheit();
            let unit = if fahr { "°F" } else { "°C" };
            let temp = format_temp(temp_c, fahr);
            let cond = self.last_condition.borrow();
            let updated = self.last_updated.borrow();
            settings.set_weather_status_text(
                format!("{city} {temp}{unit} {cond} · 更新于 {updated}").into(),
            );
        } else {
            settings.set_weather_status_text(format!("{city} · 点击右侧立即刷新同步实时天气").into());
        }
    }

    pub(crate) fn search_cities(&self, ui: &SettingsCenter, query: &str, weather: &Weather) {
        let settings = ui.global::<Settings>();
        let q = query.trim().to_string();
        self.populate_local_cities(&settings, &q, weather);

        let generation = self.search_generation.fetch_add(1, Ordering::SeqCst) + 1;
        if q.is_empty() {
            self.search_timer.stop();
            settings.set_weather_city_searching(false);
            settings.set_weather_online_cities(ModelRc::new(VecModel::default()));
            return;
        }

        settings.set_weather_city_searching(true);
        let weak_ui = ui.as_weak();
        let search_gen = Arc::clone(&self.search_generation);
        let selected_name = weather.city.clone();
        let selected_lat = weather.latitude.unwrap_or(22.5431);
        self.search_timer
            .start(TimerMode::SingleShot, Duration::from_millis(350), move || {
                let q_clone = q.clone();
                let weak_inner = weak_ui.clone();
                let gen_inner = Arc::clone(&search_gen);
                let sel_name = selected_name.clone();
                thread::spawn(move || {
                    let client = OpenMeteoClient::new();
                    let results = client.search_cities(&q_clone).unwrap_or_default();
                    let _ = slint::invoke_from_event_loop(move || {
                        if gen_inner.load(Ordering::SeqCst) != generation {
                            return;
                        }
                        let Some(ui) = weak_inner.upgrade() else {
                            return;
                        };
                        let settings = ui.global::<Settings>();
                        settings.set_weather_city_searching(false);
                        let rows: Vec<WeatherCityOption> = results
                            .into_iter()
                            .map(|item| to_city_option(&item, true, &sel_name, selected_lat))
                            .collect();
                        settings.set_weather_online_cities(ModelRc::new(VecModel::from(rows)));
                    });
                });
            });
    }

    pub(crate) fn refresh_now(
        &self,
        ui: &SettingsCenter,
        weather: Weather,
        on_done: impl Fn(&SettingsCenter, RefreshPayload) + 'static,
    ) {
        let settings = ui.global::<Settings>();
        settings.set_weather_busy(true);
        let slot: Arc<Mutex<Option<RefreshPayload>>> = Arc::new(Mutex::new(None));
        let worker_slot = Arc::clone(&slot);
        thread::spawn(move || {
            let client = OpenMeteoClient::new();
            let result = (|| -> RefreshPayload {
                let (city, lat, lon) = if weather.is_auto_ip() {
                    let item = client.locate_by_ip()?;
                    (item.name, item.latitude, item.longitude)
                } else if let (Some(lat), Some(lon)) = (weather.latitude, weather.longitude)
                    && !weather.city.trim().is_empty()
                {
                    (weather.city.trim().to_string(), lat, lon)
                } else if !weather.city.trim().is_empty() {
                    let list = client.search_cities(weather.city.trim())?;
                    let first = list
                        .into_iter()
                        .next()
                        .ok_or_else(|| format!("未找到城市：{}", weather.city))?;
                    (first.name, first.latitude, first.longitude)
                } else {
                    ("深圳".to_string(), 22.5431, 114.0579)
                };
                let snap = client.fetch_snapshot(&city, lat, lon, weather.enable_aqi)?;
                Ok((snap.temp_c, snap.condition, snap.updated_at, snap.city))
            })();
            if let Ok(mut guard) = worker_slot.lock() {
                *guard = Some(result);
            }
        });

        let weak = ui.as_weak();
        let done = RefCell::new(false);
        self.refresh_timer
            .start(TimerMode::Repeated, Duration::from_millis(80), move || {
                if *done.borrow() {
                    return;
                }
                let maybe = slot.lock().ok().and_then(|mut g| g.take());
                if let Some(res) = maybe {
                    *done.borrow_mut() = true;
                    if let Some(ui) = weak.upgrade() {
                        ui.global::<Settings>().set_weather_busy(false);
                        on_done(&ui, res);
                    }
                }
            });
    }

    pub(crate) fn relocate_ip(
        &self,
        ui: &SettingsCenter,
        on_done: impl Fn(&SettingsCenter, Result<CityItem, String>) + 'static,
    ) {
        let settings = ui.global::<Settings>();
        settings.set_weather_busy(true);
        let slot: Arc<Mutex<Option<Result<CityItem, String>>>> = Arc::new(Mutex::new(None));
        let worker_slot = Arc::clone(&slot);
        thread::spawn(move || {
            let client = OpenMeteoClient::new();
            let result = client.locate_by_ip();
            if let Ok(mut guard) = worker_slot.lock() {
                *guard = Some(result);
            }
        });

        let weak = ui.as_weak();
        let done = RefCell::new(false);
        self.relocate_timer
            .start(TimerMode::Repeated, Duration::from_millis(80), move || {
                if *done.borrow() {
                    return;
                }
                let maybe = slot.lock().ok().and_then(|mut g| g.take());
                if let Some(res) = maybe {
                    *done.borrow_mut() = true;
                    if let Some(ui) = weak.upgrade() {
                        ui.global::<Settings>().set_weather_busy(false);
                        on_done(&ui, res);
                    }
                }
            });
    }

    pub(crate) fn record_snapshot(&self, temp_c: f32, condition: String, updated: String) {
        *self.last_temp_c.borrow_mut() = Some(temp_c);
        *self.last_condition.borrow_mut() = condition;
        *self.last_updated.borrow_mut() = updated;
    }

    pub(crate) fn record_auto_ip(&self, item: &CityItem) {
        let region = item.region_label();
        let label = if region.is_empty() {
            item.name.clone()
        } else {
            format!("{} · {region}", item.name)
        };
        *self.auto_ip_label.borrow_mut() = label;
    }

    fn populate_local_cities(&self, settings: &Settings<'_>, query: &str, weather: &Weather) {
        let q = query.trim().to_lowercase();
        let selected_lat = weather.latitude.unwrap_or(22.5431);
        let rows: Vec<WeatherCityOption> = HOT_CITIES
            .iter()
            .filter(|c| {
                q.is_empty()
                    || c.name.to_lowercase().contains(&q)
                    || c.pinyin.contains(&q)
                    || c.admin1.to_lowercase().contains(&q)
            })
            .map(|c| {
                let item = c.to_city_item();
                to_city_option(&item, false, &weather.city, selected_lat)
            })
            .collect();
        settings.set_weather_local_cities(ModelRc::new(VecModel::from(rows)));
    }
}

fn to_city_option(
    item: &CityItem,
    is_online: bool,
    selected_name: &str,
    selected_lat: f64,
) -> WeatherCityOption {
    let selected = item.name == selected_name && (item.latitude - selected_lat).abs() < 0.05;
    WeatherCityOption {
        name: item.name.clone().into(),
        region: item.region_label().into(),
        coords: item.coords_short().into(),
        selected,
        is_online,
        latitude: item.latitude as f32,
        longitude: item.longitude as f32,
        timezone: item
            .timezone
            .clone()
            .unwrap_or_else(|| "auto".to_string())
            .into(),
        admin1: item.admin1.clone().unwrap_or_default().into(),
        country: item.country.clone().unwrap_or_default().into(),
    }
}

pub(crate) fn build_config_json(weather: &Weather) -> String {
    let value = json!({
        "enabled": weather.enabled,
        "show_in_island": weather.show_in_island,
        "refresh_interval_min": weather.refresh_interval_mins,
        "location_mode": weather.location_mode,
        "city": {
            "name": weather.city,
            "admin1": weather.city_admin1,
            "country": weather.city_country,
            "latitude": weather.latitude.unwrap_or(22.5431),
            "longitude": weather.longitude.unwrap_or(114.0579),
            "timezone": weather.timezone,
        },
        "enable_aqi": weather.enable_aqi,
        "temp_unit": weather.temp_unit,
        "wind_unit": weather.wind_unit,
    });
    serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".to_string())
}

/// 将文本写入 Windows 系统剪贴板（用于「复制 JSON」）
pub(crate) fn copy_text_to_clipboard(text: &str) -> bool {
    use windows::Win32::{
        Foundation::HGLOBAL,
        System::{
            DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
        },
    };
    const CF_UNICODETEXT: u32 = 13;
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = wide.len() * std::mem::size_of::<u16>();
    unsafe {
        if OpenClipboard(None).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, bytes) else {
            let _ = CloseClipboard();
            return false;
        };
        let ptr = GlobalLock(mem) as *mut u16;
        if ptr.is_null() {
            let _ = CloseClipboard();
            return false;
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        let _ = GlobalUnlock(mem);
        let ok = SetClipboardData(CF_UNICODETEXT, windows::Win32::Foundation::HANDLE(mem.0)).is_ok();
        let _ = CloseClipboard();
        let _ = HGLOBAL(mem.0);
        ok
    }
}
