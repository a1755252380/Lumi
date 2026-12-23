use std::time::{SystemTime, UNIX_EPOCH};

pub struct LunarInfo {
    pub phase_index: i32,
    pub name: &'static str,
    pub poetic_quote: &'static str,
}

/// Computes the exact synodic lunar phase (0..7) and local time-of-day poetic quote.
pub fn current_lunar_and_quote() -> LunarInfo {
    const KNOWN_NEW_MOON_SECS: f64 = 947_182_440.0;
    const SYNODIC_MONTH_SECS: f64 = 29.53058867 * 86400.0;

    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(KNOWN_NEW_MOON_SECS);

    let age = ((now_secs - KNOWN_NEW_MOON_SECS) % SYNODIC_MONTH_SECS + SYNODIC_MONTH_SECS)
        % SYNODIC_MONTH_SECS;
    let ratio = age / SYNODIC_MONTH_SECS;

    let (phase_index, name) = if ratio < 0.0625 {
        (0, "新月 · New Moon")
    } else if ratio < 0.1875 {
        (1, "蛾眉月 · Waxing Crescent")
    } else if ratio < 0.3125 {
        (2, "上弦月 · First Quarter")
    } else if ratio < 0.4375 {
        (3, "盈凸月 · Waxing Gibbous")
    } else if ratio < 0.5625 {
        (4, "满月 · Full Moon")
    } else if ratio < 0.6875 {
        (5, "亏凸月 · Waning Gibbous")
    } else if ratio < 0.8125 {
        (6, "下弦月 · Last Quarter")
    } else if ratio < 0.9375 {
        (7, "残月 · Waning Crescent")
    } else {
        (0, "新月 · New Moon")
    };

    let local_hour = (((now_secs as i64 + 8 * 3600) % 86400) + 86400) % 86400 / 3600;
    let poetic_quote = match local_hour {
        5..=10 => "晨光初醒，万物尚轻。抽一张牌，为今日定下澄明的心流坐标。",
        11..=16 => "午后浮尘喧嚣，不妨暂歇片刻，倾听内心深处最真实的回响。",
        17..=21 => "暮色四合，星盘微转。在日夜交替之际，照见未曾言说的答案。",
        _ => "夜深人静，直觉最为敏锐。向 78 张古老牌灵，轻声诉说你的疑问。",
    };

    LunarInfo {
        phase_index,
        name,
        poetic_quote,
    }
}
