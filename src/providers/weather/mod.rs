use std::{
    sync::mpsc::{self, RecvTimeoutError, SyncSender, TryRecvError},
    thread,
    time::Duration,
};

use lumi_core::{
    config::{AppConfig, Weather},
    event::{LumiEvent, WeatherSnapshot},
};
use lumi_weather::OpenMeteoClient;

use crate::{
    host::EventSink,
    runtime::{ModuleAction, ProviderModule, RuntimeContext},
};

const FETCH_ERROR: &str = "天气获取失败，点击重试";

#[derive(Default)]
pub struct WeatherProvider {
    refresh: Option<SyncSender<()>>,
}

impl ProviderModule for WeatherProvider {
    fn id(&self) -> &'static str {
        "weather"
    }

    fn on_config(
        &mut self,
        config: &AppConfig,
        previous: Option<&AppConfig>,
        ctx: &mut RuntimeContext<'_>,
    ) {
        if previous.is_some_and(|old| old.weather == config.weather) {
            return;
        }
        self.refresh = None;
        if config.weather.enabled {
            let weather = config.weather.clone();
            let events = ctx.events.clone();
            let (sender, receiver) = mpsc::sync_channel(1);
            match thread::Builder::new()
                .name("lumi-weather".into())
                .spawn(move || worker(weather, receiver, &events))
            {
                Ok(_) => self.refresh = Some(sender),
                Err(error) => {
                    eprintln!("Unable to start weather worker: {error}");
                    ctx.emit(LumiEvent::WeatherUpdated(unavailable(
                        config.weather.city.clone(),
                    )));
                }
            }
        }
    }

    fn on_action(&mut self, action: &ModuleAction, _: &mut RuntimeContext<'_>) -> bool {
        let ModuleAction::Command {
            target: "weather",
            name,
        } = action
        else {
            return false;
        };
        if name != "refresh" {
            return false;
        }
        if let Some(refresh) = &self.refresh {
            let _ = refresh.try_send(());
        }
        true
    }
}

fn worker(config: Weather, receiver: mpsc::Receiver<()>, events: &EventSink) {
    let client = OpenMeteoClient::new();
    let interval = Duration::from_secs(u64::from(config.refresh_interval_mins.clamp(10, 180)) * 60);
    let mut previous: Option<WeatherSnapshot> = None;
    let mut resolved_location: Option<(String, f64, f64)> = None;

    loop {
        let snapshot = resolve_and_fetch(&client, &config, &mut resolved_location).unwrap_or_else(
            |err| {
                eprintln!("Open-Meteo fetch failed: {err}");
                let mut snapshot = previous
                    .clone()
                    .unwrap_or_else(|| unavailable(config.city.clone()));
                snapshot.error = Some(FETCH_ERROR.into());
                snapshot
            },
        );

        let pending = match receiver.try_recv() {
            Ok(()) => true,
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => break,
        };
        if previous.as_ref() != Some(&snapshot) {
            previous = Some(snapshot.clone());
            events.send(LumiEvent::WeatherUpdated(snapshot));
        }
        if !pending
            && matches!(
                receiver.recv_timeout(interval),
                Err(RecvTimeoutError::Disconnected)
            )
        {
            break;
        }
    }
}

fn resolve_and_fetch(
    client: &OpenMeteoClient,
    config: &Weather,
    cache: &mut Option<(String, f64, f64)>,
) -> Result<WeatherSnapshot, String> {
    if config.is_auto_ip() {
        if cache.is_none() {
            let item = client.locate_by_ip()?;
            *cache = Some((item.name, item.latitude, item.longitude));
        }
    } else if cache.is_none() {
        let city = config.city.trim();
        if let (Some(lat), Some(lon)) = (config.latitude, config.longitude)
            && !city.is_empty()
        {
            *cache = Some((city.to_string(), lat, lon));
        } else if !city.is_empty() {
            let found = client.search_cities(city)?;
            let first = found
                .into_iter()
                .next()
                .ok_or_else(|| format!("未找到城市：{city}"))?;
            *cache = Some((first.name, first.latitude, first.longitude));
        } else {
            // 兜底默认深圳
            *cache = Some(("深圳".to_string(), 22.5431, 114.0579));
        }
    }

    let (city, lat, lon) = cache
        .as_ref()
        .ok_or_else(|| "无法确定目标城市坐标".to_string())?;
    client.fetch_snapshot(city, *lat, *lon, config.enable_aqi)
}

fn unavailable(city: String) -> WeatherSnapshot {
    WeatherSnapshot {
        city: if city.trim().is_empty() {
            "深圳".into()
        } else {
            city
        },
        latitude: 22.5431,
        longitude: 114.0579,
        temp_c: 0.0,
        feels_like_c: 0.0,
        condition: String::new(),
        humidity: 0,
        wind_speed_kmh: 0.0,
        wind_direction_deg: 0.0,
        uv_index: 0.0,
        aqi: None,
        pm2_5: None,
        sunrise: "--:--".into(),
        sunset: "--:--".into(),
        updated_at: "--:--".into(),
        code: 0,
        is_night: false,
        slots: Vec::new(),
        daily: Vec::new(),
        error: Some(FETCH_ERROR.into()),
    }
}
