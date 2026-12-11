use serde::{Deserialize, Serialize};

// ========== 1. Geocoding 城市搜索响应 ==========
#[derive(Debug, Deserialize)]
pub struct GeocodingResponse {
    pub results: Option<Vec<CityItem>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CityItem {
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
    pub country: Option<String>,
    pub admin1: Option<String>,
    pub timezone: Option<String>,
}

impl CityItem {
    pub fn region_label(&self) -> String {
        let mut parts = Vec::with_capacity(2);
        if let Some(admin1) = self.admin1.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            parts.push(admin1);
        }
        if let Some(country) = self.country.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            parts.push(country);
        }
        parts.join(" · ")
    }

    pub fn coords_short(&self) -> String {
        let lat_dir = if self.latitude >= 0.0 { 'N' } else { 'S' };
        let lon_dir = if self.longitude >= 0.0 { 'E' } else { 'W' };
        format!(
            "{:.2}°{}, {:.2}°{}",
            self.latitude.abs(),
            lat_dir,
            self.longitude.abs(),
            lon_dir
        )
    }
}

/// 内置热门城市（用于设置中心 Combobox 默认列表与本地即时搜索）
#[derive(Debug, Clone, Copy)]
pub struct HotCity {
    pub name: &'static str,
    pub pinyin: &'static str,
    pub admin1: &'static str,
    pub country: &'static str,
    pub latitude: f64,
    pub longitude: f64,
    pub timezone: &'static str,
}

impl HotCity {
    pub fn to_city_item(self) -> CityItem {
        CityItem {
            name: self.name.to_string(),
            latitude: self.latitude,
            longitude: self.longitude,
            country: Some(self.country.to_string()),
            admin1: Some(self.admin1.to_string()),
            timezone: Some(self.timezone.to_string()),
        }
    }
}

pub const HOT_CITIES: &[HotCity] = &[
    HotCity { name: "深圳", pinyin: "shenzhen", admin1: "广东省", country: "中国", latitude: 22.5431, longitude: 114.0579, timezone: "Asia/Shanghai" },
    HotCity { name: "北京", pinyin: "beijing", admin1: "北京市", country: "中国", latitude: 39.9042, longitude: 116.4074, timezone: "Asia/Shanghai" },
    HotCity { name: "上海", pinyin: "shanghai", admin1: "上海市", country: "中国", latitude: 31.2304, longitude: 121.4737, timezone: "Asia/Shanghai" },
    HotCity { name: "广州", pinyin: "guangzhou", admin1: "广东省", country: "中国", latitude: 23.1291, longitude: 113.2644, timezone: "Asia/Shanghai" },
    HotCity { name: "杭州", pinyin: "hangzhou", admin1: "浙江省", country: "中国", latitude: 30.2741, longitude: 120.1551, timezone: "Asia/Shanghai" },
    HotCity { name: "成都", pinyin: "chengdu", admin1: "四川省", country: "中国", latitude: 30.5728, longitude: 104.0668, timezone: "Asia/Shanghai" },
    HotCity { name: "武汉", pinyin: "wuhan", admin1: "湖北省", country: "中国", latitude: 30.5928, longitude: 114.3055, timezone: "Asia/Shanghai" },
    HotCity { name: "南京", pinyin: "nanjing", admin1: "江苏省", country: "中国", latitude: 32.0603, longitude: 118.7969, timezone: "Asia/Shanghai" },
    HotCity { name: "重庆", pinyin: "chongqing", admin1: "重庆市", country: "中国", latitude: 29.5630, longitude: 106.5516, timezone: "Asia/Shanghai" },
    HotCity { name: "西安", pinyin: "xian", admin1: "陕西省", country: "中国", latitude: 34.3416, longitude: 108.9398, timezone: "Asia/Shanghai" },
    HotCity { name: "香港", pinyin: "xianggang hongkong", admin1: "香港特别行政区", country: "中国", latitude: 22.3193, longitude: 114.1694, timezone: "Asia/Hong_Kong" },
    HotCity { name: "东京", pinyin: "dongjing tokyo", admin1: "东京都", country: "日本", latitude: 35.6762, longitude: 139.6503, timezone: "Asia/Tokyo" },
];

// ========== 2. Forecast 天气响应 ==========
#[derive(Debug, Deserialize)]
pub struct ForecastResponse {
    pub current: CurrentWeather,
    pub hourly: HourlyWeather,
    pub daily: DailyWeather,
}

#[derive(Debug, Deserialize)]
pub struct CurrentWeather {
    pub time: String,
    pub temperature_2m: f64,
    pub relative_humidity_2m: i32,
    pub apparent_temperature: f64,
    pub is_day: i32,
    pub weather_code: i32,
    pub wind_speed_10m: f64,
    #[serde(default)]
    pub wind_direction_10m: f64,
}

#[derive(Debug, Deserialize)]
pub struct HourlyWeather {
    pub time: Vec<String>,
    pub temperature_2m: Vec<f64>,
    pub weather_code: Vec<i32>,
    #[serde(default)]
    pub precipitation_probability: Vec<Option<i32>>,
    #[serde(default)]
    pub is_day: Vec<Option<i32>>,
}

#[derive(Debug, Deserialize)]
pub struct DailyWeather {
    pub time: Vec<String>,
    pub weather_code: Vec<i32>,
    pub temperature_2m_max: Vec<f64>,
    pub temperature_2m_min: Vec<f64>,
    #[serde(default)]
    pub sunrise: Vec<String>,
    #[serde(default)]
    pub sunset: Vec<String>,
    #[serde(default)]
    pub uv_index_max: Vec<Option<f64>>,
    #[serde(default)]
    pub precipitation_probability_max: Vec<Option<i32>>,
}

// ========== 3. Air Quality 空气质量响应 ==========
#[derive(Debug, Deserialize)]
pub struct AirQualityResponse {
    pub current: CurrentAqi,
}

#[derive(Debug, Deserialize)]
pub struct CurrentAqi {
    pub us_aqi: Option<f64>,
    pub pm2_5: Option<f64>,
}
