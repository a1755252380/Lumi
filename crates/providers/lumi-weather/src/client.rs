use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    thread,
};

use chrono::{Datelike, Local, NaiveDate, Timelike};
use lumi_core::event::{WeatherDailySlot, WeatherForecastSlot, WeatherSnapshot};
use serde::de::DeserializeOwned;
use windows::{
    Win32::Networking::WinHttp::*,
    core::{HSTRING, PCWSTR, w},
};

use crate::models::{AirQualityResponse, CityItem, ForecastResponse, GeocodingResponse};

#[path = "backup.rs"]
mod backup;

const RATE_LIMIT: &str = "天气服务限流";
const BODY_LIMIT: usize = 512 * 1024;

/// 天气图标视觉分类
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WmoKind {
    Clear,
    Cloudy,
    Overcast,
    Rain,
    Snow,
    Storm,
}

/// Open-Meteo 天气客户端，预报失败时回退至 wttr.in（基于 Windows 原生 WinHttp，自动遵守系统代理，免 API Key）
#[derive(Debug, Default, Clone, Copy)]
pub struct OpenMeteoClient;

impl OpenMeteoClient {
    pub fn new() -> Self {
        Self
    }

    /// 1. 城市搜索（Open-Meteo Geocoding API，用于设置中心可搜索下拉框）
    pub fn search_cities(&self, keyword: &str) -> Result<Vec<CityItem>, String> {
        let keyword = keyword.trim();
        if keyword.is_empty() {
            return Ok(Vec::new());
        }
        let path = format!(
            "/v1/search?name={}&count=6&language=zh&format=json",
            encode_query(keyword)
        );
        let resp: GeocodingResponse = get_json(w!("geocoding-api.open-meteo.com"), &path)?;
        Ok(resp.results.unwrap_or_default())
    }

    /// 2. 自动 IP 定位（geojs 优先，ipwho.is 兜底）
    pub fn locate_by_ip(&self) -> Result<CityItem, String> {
        if let Ok(value) = get_json::<serde_json::Value>(w!("get.geojs.io"), "/v1/ip/geo.json")
            && let Some(city) = parse_ip_city(&value, "city", "region", "country", "timezone")
        {
            return Ok(city);
        }
        let value: serde_json::Value = get_json(w!("ipwho.is"), "/")?;
        parse_ip_city(&value, "city", "region", "country", "timezone")
            .ok_or_else(|| "无法从 IP 定位服务解析有效经纬度".to_string())
    }

    /// 3. 并发拉取 Open-Meteo Forecast + Air Quality，组装大板快照
    pub fn fetch_snapshot(
        &self,
        city_name: &str,
        lat: f64,
        lon: f64,
        enable_aqi: bool,
    ) -> Result<WeatherSnapshot, String> {
        let forecast_path = format!(
            concat!(
                "/v1/forecast?latitude={}&longitude={}",
                "&current=temperature_2m,relative_humidity_2m,apparent_temperature,is_day,weather_code,wind_speed_10m,wind_direction_10m",
                "&hourly=temperature_2m,precipitation_probability,weather_code,is_day",
                "&daily=weather_code,temperature_2m_max,temperature_2m_min,sunrise,sunset,uv_index_max,precipitation_probability_max",
                "&timezone=auto&forecast_days=5"
            ),
            lat, lon
        );
        let aqi_path = format!(
            "/v1/air-quality?latitude={}&longitude={}&current=us_aqi,pm2_5&timezone=auto",
            lat, lon
        );

        // 两个天气源分别冷却，防止连续点刷新使限流持续。冷却期间不阻塞工作线程。
        static AIR: Cooldown = Cooldown::new();
        static BACKUP: Cooldown = Cooldown::new();
        let fallback = |primary: String| {
            BACKUP
                .request(|| backup::fetch(city_name, lat, lon))
                .map_err(|error| format!("{primary}；备用源：{error}"))
        };
        if PRIMARY.active() {
            return fallback(RATE_LIMIT.into());
        }
        // 空气质量失败不影响天气预报。
        let (forecast_res, aqi_res) = thread::scope(|scope| {
            let f_handle = scope.spawn(|| {
                PRIMARY.request(|| {
                    get_json::<ForecastResponse>(w!("api.open-meteo.com"), &forecast_path)
                })
            });
            let a_handle = scope.spawn(|| {
                if !enable_aqi {
                    return Ok(None);
                }
                AIR.request(|| {
                    get_json::<AirQualityResponse>(w!("air-quality-api.open-meteo.com"), &aqi_path)
                })
                .map(Some)
            });
            let f = f_handle
                .join()
                .unwrap_or_else(|_| Err("天气请求线程异常".to_string()));
            let a = a_handle.join().ok().and_then(Result::ok).flatten();
            (f, a)
        });

        let forecast = match forecast_res {
            Ok(value) if !value.hourly.time.is_empty() && !value.daily.time.is_empty() => value,
            Ok(_) => return fallback("主源预报为空".into()),
            Err(error) => return fallback(error),
        };
        let current = forecast.current;
        let code = current.weather_code.max(0) as u16;

        // 组装 7 个逐小时节点（从当前小时起，每 3 小时取 1 个点，严格对齐设计稿）
        let now_iso_hour = current.time.get(..13).unwrap_or("");
        let start_idx = forecast
            .hourly
            .time
            .iter()
            .position(|t| !now_iso_hour.is_empty() && t.starts_with(now_iso_hour))
            .unwrap_or(0);

        let hourly_len = forecast.hourly.time.len();
        let mut slots = Vec::with_capacity(7);
        if hourly_len > 0 {
            for i in 0..7 {
                let idx = (start_idx + i * 3).min(hourly_len - 1);
                let raw_time = forecast
                    .hourly
                    .time
                    .get(idx)
                    .and_then(|s| s.get(11..16))
                    .unwrap_or("--:--");
                let temp = forecast
                    .hourly
                    .temperature_2m
                    .get(idx)
                    .copied()
                    .unwrap_or(current.temperature_2m) as f32;
                let h_code = forecast
                    .hourly
                    .weather_code
                    .get(idx)
                    .copied()
                    .unwrap_or(current.weather_code)
                    .max(0) as u16;
                let precip = forecast
                    .hourly
                    .precipitation_probability
                    .get(idx)
                    .and_then(|v| *v)
                    .unwrap_or(0)
                    .clamp(0, 100) as u8;
                let is_day = forecast
                    .hourly
                    .is_day
                    .get(idx)
                    .and_then(|v| *v)
                    .unwrap_or(1)
                    != 0;
                slots.push(WeatherForecastSlot {
                    hour: if i == 0 {
                        "现在".to_string()
                    } else {
                        raw_time.to_string()
                    },
                    temp_c: temp,
                    code: h_code,
                    precip_prob: precip,
                    is_night: !is_day,
                });
            }
        }

        // 组装未来 5 天预报
        let mut daily = Vec::with_capacity(forecast.daily.time.len().min(5));
        for (idx, date_str) in forecast.daily.time.iter().take(5).enumerate() {
            let day_label = match idx {
                0 => "今天".to_string(),
                1 => "明天".to_string(),
                _ => weekday_zh(date_str),
            };
            let d_code = forecast
                .daily
                .weather_code
                .get(idx)
                .copied()
                .unwrap_or(0)
                .max(0) as u16;
            let min_c = forecast
                .daily
                .temperature_2m_min
                .get(idx)
                .copied()
                .unwrap_or(current.temperature_2m) as f32;
            let max_c = forecast
                .daily
                .temperature_2m_max
                .get(idx)
                .copied()
                .unwrap_or(current.temperature_2m) as f32;
            let precip = forecast
                .daily
                .precipitation_probability_max
                .get(idx)
                .and_then(|v| *v)
                .unwrap_or(0)
                .clamp(0, 100) as u8;
            let sunrise = forecast
                .daily
                .sunrise
                .get(idx)
                .and_then(|s| s.get(11..16))
                .unwrap_or("06:30")
                .to_string();
            let sunset = forecast
                .daily
                .sunset
                .get(idx)
                .and_then(|s| s.get(11..16))
                .unwrap_or("18:00")
                .to_string();
            let uv_max = forecast
                .daily
                .uv_index_max
                .get(idx)
                .and_then(|v| *v)
                .unwrap_or(0.0)
                .max(0.0) as f32;
            daily.push(WeatherDailySlot {
                day: day_label,
                code: d_code,
                precip_prob: precip,
                min_c,
                max_c,
                sunrise,
                sunset,
                uv_max,
            });
        }

        let today_sunrise = daily
            .first()
            .map(|d| d.sunrise.clone())
            .unwrap_or_else(|| "06:30".to_string());
        let today_sunset = daily
            .first()
            .map(|d| d.sunset.clone())
            .unwrap_or_else(|| "18:00".to_string());
        let today_uv = if current.is_day == 0 {
            0.0
        } else {
            daily.first().map(|d| d.uv_max).unwrap_or(0.0)
        };

        let now = Local::now();
        let updated_at = format!("{:02}:{:02}", now.hour(), now.minute());

        Ok(WeatherSnapshot {
            city: city_name.to_string(),
            latitude: lat,
            longitude: lon,
            temp_c: current.temperature_2m as f32,
            feels_like_c: current.apparent_temperature as f32,
            condition: wmo_code_to_zh(code as i32).to_string(),
            humidity: current.relative_humidity_2m.clamp(0, 100) as u8,
            wind_speed_kmh: current.wind_speed_10m.max(0.0) as f32,
            wind_direction_deg: current.wind_direction_10m as f32,
            uv_index: today_uv,
            aqi: aqi_res
                .as_ref()
                .and_then(|a| a.current.us_aqi)
                .map(|v| v.round().clamp(0.0, 999.0) as u16),
            pm2_5: aqi_res
                .as_ref()
                .and_then(|a| a.current.pm2_5)
                .map(|v| v as f32),
            sunrise: today_sunrise,
            sunset: today_sunset,
            updated_at,
            code,
            is_night: current.is_day == 0,
            slots,
            daily,
            error: None,
        })
    }
}

/// WMO 标准天气码转中文描述
pub fn wmo_code_to_zh(code: i32) -> &'static str {
    match code {
        0 => "晴朗",
        1 => "大部晴朗",
        2 => "多云",
        3 => "阴天",
        45 => "有雾",
        48 => "雾凇",
        51 => "毛毛雨",
        53 => "小雨",
        55 => "中雨",
        56 | 57 => "冻毛毛雨",
        61 => "小雨",
        63 => "中雨",
        65 => "大雨",
        66 | 67 => "冻雨",
        71 => "小雪",
        73 => "中雪",
        75 => "大雪",
        77 => "雪粒",
        80 => "阵雨",
        81 | 82 => "强阵雨",
        85 | 86 => "阵雪",
        95 => "雷阵雨",
        96 | 99 => "雷暴冰雹",
        _ => "多云",
    }
}

pub fn wmo_code_kind(code: u16) -> WmoKind {
    match code {
        0 | 1 => WmoKind::Clear,
        2 | 45 | 48 => WmoKind::Cloudy,
        3 => WmoKind::Overcast,
        51..=67 | 80..=82 => WmoKind::Rain,
        71..=77 | 85 | 86 => WmoKind::Snow,
        95..=99 => WmoKind::Storm,
        _ => WmoKind::Cloudy,
    }
}

pub fn format_temp(temp_c: f32, fahrenheit: bool) -> i32 {
    if fahrenheit {
        (temp_c * 9.0 / 5.0 + 32.0).round() as i32
    } else {
        temp_c.round() as i32
    }
}

pub fn wind_direction_zh(deg: f32) -> &'static str {
    const DIRS: [&str; 8] = [
        "北风",
        "东北风",
        "东风",
        "东南风",
        "南风",
        "西南风",
        "西风",
        "西北风",
    ];
    let normalized = deg.rem_euclid(360.0);
    let idx = ((normalized / 45.0).round() as usize) % 8;
    DIRS[idx]
}

pub fn wind_level_zh(kmh: f32) -> &'static str {
    if kmh < 6.0 {
        "软风"
    } else if kmh < 12.0 {
        "轻风"
    } else if kmh < 20.0 {
        "微风"
    } else if kmh < 29.0 {
        "和风"
    } else if kmh < 39.0 {
        "清风"
    } else {
        "强风"
    }
}

pub fn wind_beaufort_level(kmh: f32) -> u8 {
    match kmh {
        v if v < 1.0 => 0,
        v if v < 6.0 => 1,
        v if v < 12.0 => 2,
        v if v < 20.0 => 3,
        v if v < 29.0 => 4,
        v if v < 39.0 => 5,
        v if v < 50.0 => 6,
        v if v < 62.0 => 7,
        v if v < 75.0 => 8,
        v if v < 89.0 => 9,
        v if v < 103.0 => 10,
        v if v < 118.0 => 11,
        _ => 12,
    }
}

pub fn aqi_label(aqi: u16) -> &'static str {
    if aqi <= 50 {
        "优"
    } else if aqi <= 100 {
        "良"
    } else if aqi <= 150 {
        "轻度污染"
    } else {
        "重度污染"
    }
}

pub fn uv_meta(uv: f32) -> (&'static str, &'static str) {
    if uv < 3.0 {
        ("弱", "无需特别防护")
    } else if uv < 6.0 {
        ("中等", "适当防晒")
    } else if uv < 8.0 {
        ("较强", "注意防晒")
    } else {
        ("极强", "减少外出")
    }
}

pub fn humidity_desc(humidity: u8) -> &'static str {
    if humidity < 35 {
        "空气偏干"
    } else if humidity <= 65 {
        "体感舒适"
    } else if humidity <= 80 {
        "略显潮湿"
    } else {
        "空气潮湿"
    }
}

/// 根据日出/日落时间（HH:MM）和当前本地时间计算太阳轨迹进度 (0.0..=1.0)
pub fn sun_progress(sunrise: &str, sunset: &str, is_night: bool) -> f32 {
    let parse_mins = |s: &str| -> Option<f32> {
        let (h, m) = s.split_once(':')?;
        let h: f32 = h.parse().ok()?;
        let m: f32 = m.parse().ok()?;
        Some(h * 60.0 + m)
    };
    let (Some(sr), Some(ss)) = (parse_mins(sunrise), parse_mins(sunset)) else {
        return if is_night { 1.0 } else { 0.58 };
    };
    if ss <= sr {
        return if is_night { 1.0 } else { 0.58 };
    }
    let now = Local::now();
    let cur = now.hour() as f32 * 60.0 + now.minute() as f32;
    ((cur - sr) / (ss - sr)).clamp(0.0, 1.0)
}

fn weekday_zh(date_str: &str) -> String {
    let Ok(date) = NaiveDate::parse_from_str(date_str, "%Y-%m-%d") else {
        return date_str.to_string();
    };
    match date.weekday() {
        chrono::Weekday::Mon => "周一",
        chrono::Weekday::Tue => "周二",
        chrono::Weekday::Wed => "周三",
        chrono::Weekday::Thu => "周四",
        chrono::Weekday::Fri => "周五",
        chrono::Weekday::Sat => "周六",
        chrono::Weekday::Sun => "周日",
    }
    .to_string()
}

fn parse_ip_city(
    value: &serde_json::Value,
    city_key: &str,
    region_key: &str,
    country_key: &str,
    tz_key: &str,
) -> Option<CityItem> {
    let coord = |key: &str| -> Option<f64> {
        let v = value.get(key)?;
        v.as_f64().or_else(|| v.as_str()?.parse::<f64>().ok())
    };
    let latitude = coord("latitude")?;
    let longitude = coord("longitude")?;
    if !(-90.0..=90.0).contains(&latitude) || !(-180.0..=180.0).contains(&longitude) {
        return None;
    }
    let name = value
        .get(city_key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_string();
    let admin1 = value
        .get(region_key)
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let country = value
        .get(country_key)
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let timezone = value
        .get(tz_key)
        .and_then(|v| {
            v.as_str()
                .or_else(|| v.get("id").and_then(|id| id.as_str()))
        })
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    Some(CityItem {
        name,
        latitude,
        longitude,
        country,
        admin1,
        timezone,
    })
}

fn encode_query(input: &str) -> String {
    use std::fmt::Write;
    let mut encoded = String::new();
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

struct HttpHandle(*mut c_void);

impl HttpHandle {
    fn new(handle: *mut c_void) -> Option<Self> {
        if handle.is_null() {
            None
        } else {
            Some(Self(handle))
        }
    }
}

impl Drop for HttpHandle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

static PRIMARY: Cooldown = Cooldown::new();

struct Cooldown(std::sync::Mutex<Option<std::time::Instant>>);

impl Cooldown {
    const fn new() -> Self {
        Self(std::sync::Mutex::new(None))
    }

    fn active(&self) -> bool {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some_and(|start| start.elapsed().as_secs() < 300)
    }

    fn request<T>(&self, send: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        if self.active() {
            return Err(RATE_LIMIT.into());
        }
        let result = send();
        if result.as_ref().is_err_and(|e| e == RATE_LIMIT) {
            *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::time::Instant::now());
        }
        result
    }
}

fn get_json<T: DeserializeOwned>(host: PCWSTR, path: &str) -> Result<T, String> {
    let session = HttpHandle::new(unsafe {
        WinHttpOpen(
            w!("Lumi-Weather/2.0"),
            if lumi_core::proxy::follow_system() {
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY
            } else {
                windows::Win32::Networking::WinHttp::WINHTTP_ACCESS_TYPE_NO_PROXY
            },
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        )
    })
    .ok_or_else(|| "WinHttp 初始化失败".to_string())?;
    unsafe { WinHttpSetTimeouts(session.0, 8000, 8000, 8000, 8000) }
        .map_err(|e| format!("设置超时失败: {e}"))?;
    let connection = HttpHandle::new(unsafe { WinHttpConnect(session.0, host, 443, 0) })
        .ok_or_else(|| "建立连接失败".to_string())?;
    let path_h = HSTRING::from(path);
    let request = HttpHandle::new(unsafe {
        WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            &path_h,
            PCWSTR::null(),
            PCWSTR::null(),
            null(),
            WINHTTP_FLAG_SECURE,
        )
    })
    .ok_or_else(|| "创建请求失败".to_string())?;
    unsafe {
        WinHttpSendRequest(request.0, None, None, 0, 0, 0)
            .map_err(|e| format!("发送请求失败: {e}"))?;
        WinHttpReceiveResponse(request.0, null_mut()).map_err(|e| format!("接收响应失败: {e}"))?;
    }

    let mut status = 0u32;
    let mut length = size_of::<u32>() as u32;
    unsafe {
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status as *mut u32).cast()),
            &mut length,
            null_mut(),
        )
        .map_err(|e| format!("读取状态码失败: {e}"))?;
    }
    if status == 429 {
        return Err(RATE_LIMIT.into());
    }
    if !(200..300).contains(&status) {
        return Err(format!("HTTP 状态异常: {status}"));
    }

    let mut body = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        let mut count = 0;
        unsafe {
            WinHttpReadData(
                request.0,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                &mut count,
            )
        }
        .map_err(|e| format!("读取响应体失败: {e}"))?;
        if count == 0 {
            break;
        }
        if body.len() + count as usize > BODY_LIMIT {
            return Err("响应体超出大小限制".to_string());
        }
        body.extend_from_slice(&buffer[..count as usize]);
    }
    serde_json::from_slice(&body).map_err(|e| format!("解析 JSON 失败: {e}"))
}

#[test]
fn rate_limit_suppresses_requests_until_cooldown_expires() {
    let limit = Cooldown::new();
    assert!(limit.request::<()>(|| Err(RATE_LIMIT.into())).is_err());
    assert!(
        limit
            .request::<()>(|| panic!("限流期间不应发起请求"))
            .is_err()
    );
    *limit.0.lock().unwrap() =
        Some(std::time::Instant::now() - std::time::Duration::from_secs(301));
    assert!(limit.request(|| Ok(())).is_ok());
}
