use super::{get_json, weekday_zh, wmo_code_to_zh};
use chrono::{Local, NaiveDate, NaiveTime, Timelike};
use lumi_core::event::{WeatherDailySlot, WeatherForecastSlot, WeatherSnapshot};
use serde_json::Value;
use windows::core::w;

const INVALID: &str = "备用天气数据不完整";

pub(super) fn fetch(city: &str, lat: f64, lon: f64) -> Result<WeatherSnapshot, String> {
    // 备用源只接收约一公里精度的坐标，不携带城市名或设备标识。
    let path = format!("/{lat:.2},{lon:.2}?format=j1");
    let data = get_json(w!("wttr.in"), &path)?;
    parse(&data, city, lat, lon, Local::now().time())
}

fn field<'a>(v: &'a Value, key: &str) -> Result<&'a str, String> {
    v[key].as_str().ok_or_else(|| INVALID.into())
}

fn number(v: &Value, key: &str) -> Result<f32, String> {
    field(v, key)?
        .parse::<f32>()
        .ok()
        .filter(|n| n.is_finite())
        .ok_or_else(|| INVALID.into())
}

// wttr.in 使用 World Weather Online 编码，先转换为面板通用的 WMO 分类。
fn code(v: &Value) -> Result<u16, String> {
    Ok(match field(v, "weatherCode")? {
        "113" => 0,
        "116" => 2,
        "119" | "122" => 3,
        "143" | "248" => 45,
        "260" => 48,
        "176" | "353" => 80,
        "263" | "266" => 51,
        "281" | "284" => 56,
        "293" | "296" => 61,
        "299" | "302" => 63,
        "305" | "308" => 65,
        "185" | "311" | "314" => 66,
        "356" | "359" => 81,
        "179" | "323" | "326" => 71,
        "329" | "332" => 73,
        "227" | "230" | "335" | "338" => 75,
        "182" | "317" | "320" | "350" | "362" | "365" | "374" | "377" => 77,
        "368" | "371" => 85,
        "200" | "386" | "389" | "392" | "395" => 95,
        _ => return Err(INVALID.into()),
    })
}

fn sun(v: &Value, key: &str) -> Result<NaiveTime, String> {
    NaiveTime::parse_from_str(field(v, key)?, "%I:%M %p").map_err(|_| INVALID.into())
}

fn parse(
    data: &Value,
    city: &str,
    lat: f64,
    lon: f64,
    now: NaiveTime,
) -> Result<WeatherSnapshot, String> {
    let current = &data["current_condition"][0];
    let current_code = code(current)?;
    let temp = number(current, "temp_C")?;
    let mut daily = Vec::new();
    let mut slots = Vec::new();
    for (i, day) in data["weather"]
        .as_array()
        .ok_or(INVALID)?
        .iter()
        .take(5)
        .enumerate()
    {
        let date = field(day, "date")?;
        NaiveDate::parse_from_str(date, "%Y-%m-%d").map_err(|_| INVALID)?;
        let astro = &day["astronomy"][0];
        let rise = sun(astro, "sunrise")?;
        let set = sun(astro, "sunset")?;
        let night = |time| time < rise || time >= set;
        let hours = day["hourly"].as_array().ok_or(INVALID)?;
        let mut peak = 0;
        for h in hours {
            let hour = field(h, "time")?.parse::<u32>().map_err(|_| INVALID)? / 100;
            let time = NaiveTime::from_hms_opt(hour, 0, 0).ok_or(INVALID)?;
            let rain = number(h, "chanceofrain")?.clamp(0., 100.) as u8;
            peak = peak.max(rain);
            // 备用源每三小时一个预报点，当前时段使用实况，后续仅显示真实预报点。
            if slots.len() == 7 || (i == 0 && hour < now.hour() / 3 * 3) {
                continue;
            }
            let first = slots.is_empty();
            slots.push(WeatherForecastSlot {
                hour: if first {
                    "现在".into()
                } else {
                    time.format("%H:%M").to_string()
                },
                temp_c: if first { temp } else { number(h, "tempC")? },
                code: if first { current_code } else { code(h)? },
                precip_prob: rain,
                is_night: night(if first { now } else { time }),
            });
        }
        daily.push(WeatherDailySlot {
            day: match i {
                0 => "今天".into(),
                1 => "明天".into(),
                _ => weekday_zh(date),
            },
            code: code(hours.get(hours.len() / 2).ok_or(INVALID)?)?,
            precip_prob: peak,
            min_c: number(day, "mintempC")?,
            max_c: number(day, "maxtempC")?,
            sunrise: rise.format("%H:%M").to_string(),
            sunset: set.format("%H:%M").to_string(),
            uv_max: number(day, "uvIndex")?,
        });
    }
    let today = daily.first().ok_or(INVALID)?;
    let is_night = slots.first().ok_or(INVALID)?.is_night;
    Ok(WeatherSnapshot {
        city: city.into(),
        latitude: lat,
        longitude: lon,
        temp_c: temp,
        feels_like_c: number(current, "FeelsLikeC")?,
        condition: wmo_code_to_zh(current_code.into()).into(),
        humidity: number(current, "humidity")?.clamp(0., 100.) as u8,
        wind_speed_kmh: number(current, "windspeedKmph")?,
        wind_direction_deg: number(current, "winddirDegree")?,
        uv_index: number(current, "uvIndex")?,
        aqi: None,
        pm2_5: None,
        sunrise: today.sunrise.clone(),
        sunset: today.sunset.clone(),
        updated_at: now.format("%H:%M").to_string(),
        code: current_code,
        is_night,
        slots,
        daily,
        error: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_rejects_incomplete_data_and_converts_weather_codes() {
        assert!(parse(&Value::Null, "测试", 0., 0., NaiveTime::MIN).is_err());
        assert_eq!(code(&serde_json::json!({"weatherCode":"113"})).unwrap(), 0);
        assert_eq!(code(&serde_json::json!({"weatherCode":"302"})).unwrap(), 63);
        assert_eq!(
            sun(&serde_json::json!({"sunset":"05:41 PM"}), "sunset")
                .unwrap()
                .hour(),
            17
        );
    }

    #[test]
    #[ignore = "访问真实天气服务"]
    fn live_backup() {
        // 只模拟主源已限流，备用源通过实际的 WinHTTP 网络路径获取。
        let _ = super::super::PRIMARY.request::<()>(|| Err(super::super::RATE_LIMIT.into()));
        let result = crate::OpenMeteoClient::new().fetch_snapshot("深圳", 22.5431, 114.0579, true);
        *super::super::PRIMARY.0.lock().unwrap() = None;
        let result = result.unwrap();
        assert_eq!(result.slots.len(), 7);
        assert!(result.daily.len() >= 3);
        assert!(result.aqi.is_none());
    }
}
