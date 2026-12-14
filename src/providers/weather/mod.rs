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
    let path = AppConfig::data_dir().join("cache").join("weather.json");
    let mut cached = read_cache(&path, &config);
    let mut previous = cached.as_ref().map(Cache::stale);
    if let Some(snapshot) = previous.clone() {
        events.send(LumiEvent::WeatherUpdated(snapshot));
    }
    let mut resolved_location = None;
    let mut failures = 0u32;

    loop {
        let result = resolve_and_fetch(&client, &config, &mut resolved_location);
        // 配置变更会断开旧通道；旧请求结束后不能覆盖新城市或其缓存。
        let pending = match receiver.try_recv() {
            Ok(()) => true,
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => break,
        };
        let (snapshot, wait) = match result {
            Ok(snapshot) => {
                failures = 0;
                let entry = Cache {
                    saved: std::time::SystemTime::now(),
                    config: config.clone(),
                    snapshot: snapshot.clone(),
                };
                if let Err(err) = entry.save(&path) {
                    eprintln!("天气缓存写入失败：{err}");
                }
                cached = Some(entry);
                (snapshot, interval)
            }
            Err(err) => {
                eprintln!("天气更新失败：{err}");
                failures = failures.saturating_add(1);
                let limited = err.contains("限流");
                let snapshot = cached
                    .as_ref()
                    .filter(|entry| entry.valid(&config, std::time::SystemTime::now()))
                    .filter(|entry| {
                        resolved_location.as_ref().is_none_or(|(_, lat, lon)| {
                            entry.snapshot.latitude == *lat && entry.snapshot.longitude == *lon
                        })
                    })
                    .map(Cache::stale)
                    .unwrap_or_else(|| {
                        let mut empty = unavailable(config.city.clone());
                        if limited {
                            empty.error = Some("天气服务限流，稍后自动重试".into());
                        }
                        empty
                    });
                (snapshot, retry_delay(failures, limited))
            }
        };
        if previous.as_ref() != Some(&snapshot) {
            previous = Some(snapshot.clone());
            events.send(LumiEvent::WeatherUpdated(snapshot));
        }
        if !pending
            && matches!(
                receiver.recv_timeout(wait),
                Err(RecvTimeoutError::Disconnected)
            )
        {
            break;
        }
    }
}

// 开机网络尚未就绪时先快速恢复，连续失败后逐渐退避。
fn retry_delay(failures: u32, limited: bool) -> Duration {
    let seconds = if limited {
        300
    } else {
        (30 << failures.saturating_sub(1).min(5)).min(600)
    };
    Duration::from_secs(seconds)
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Cache {
    saved: std::time::SystemTime,
    config: Weather,
    snapshot: WeatherSnapshot,
}

impl Cache {
    fn valid(&self, config: &Weather, now: std::time::SystemTime) -> bool {
        self.config.location_mode == config.location_mode
            && self.config.city == config.city
            && self.config.latitude == config.latitude
            && self.config.longitude == config.longitude
            && self.config.enable_aqi == config.enable_aqi
            && self.snapshot.error.is_none()
            && (1..=7).contains(&self.snapshot.slots.len())
            && (1..=5).contains(&self.snapshot.daily.len())
            && now
                .duration_since(self.saved)
                .is_ok_and(|age| age.as_secs() < 6 * 3600)
    }

    fn stale(&self) -> WeatherSnapshot {
        let mut snapshot = self.snapshot.clone();
        snapshot.error = Some("缓存".into());
        // 旧实况不应继续标为“现在”，保留原始更新时间。
        if let Some(slot) = snapshot.slots.first_mut() {
            slot.hour.clone_from(&snapshot.updated_at);
        }
        snapshot
    }

    fn save(&self, path: &std::path::Path) -> std::io::Result<()> {
        AppConfig::atomic_write(path, &serde_json::to_vec(self)?)
    }
}

fn read_cache(path: &std::path::Path, config: &Weather) -> Option<Cache> {
    use std::io::Read;
    let file = std::fs::File::open(path).ok()?;
    let entry: Cache = serde_json::from_reader(file.take(64 * 1024)).ok()?;
    entry
        .valid(config, std::time::SystemTime::now())
        .then_some(entry)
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

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_core::event::{WeatherDailySlot, WeatherForecastSlot};

    #[test]
    fn retry_backoff_is_bounded() {
        assert_eq!(retry_delay(1, false).as_secs(), 30);
        assert_eq!(retry_delay(2, false).as_secs(), 60);
        assert_eq!(retry_delay(u32::MAX, false).as_secs(), 600);
        assert_eq!(retry_delay(1, true).as_secs(), 300);
    }

    #[test]
    fn cache_survives_restart_but_rejects_other_locations_and_expired_data() {
        let mut config = Weather::default();
        let mut snapshot = unavailable(config.city.clone());
        snapshot.error = None;
        snapshot.slots.push(WeatherForecastSlot {
            hour: "现在".into(),
            temp_c: 18.,
            code: 2,
            precip_prob: 10,
            is_night: false,
        });
        snapshot.daily.push(WeatherDailySlot {
            day: "今天".into(),
            code: 2,
            precip_prob: 10,
            min_c: 12.,
            max_c: 22.,
            sunrise: "06:00".into(),
            sunset: "18:00".into(),
            uv_max: 4.,
        });
        let now = std::time::SystemTime::now();
        let cache = Cache {
            saved: now,
            config: config.clone(),
            snapshot,
        };
        let path =
            std::env::temp_dir().join(format!("lumi-weather-test-{}.json", std::process::id()));
        cache.save(&path).unwrap();
        let loaded = read_cache(&path, &config).unwrap();
        assert!(loaded.stale().error.is_some());
        assert_eq!(loaded.snapshot, cache.snapshot);
        assert!(!loaded.valid(&config, now + Duration::from_secs(21600)));
        assert!(!loaded.valid(&config, now - Duration::from_secs(1)));
        config.longitude = Some(120.);
        assert!(read_cache(&path, &config).is_none());
        std::fs::write(&path, b"{").unwrap();
        assert!(read_cache(&path, &Weather::default()).is_none());
        std::fs::remove_file(path).unwrap();
    }
}
