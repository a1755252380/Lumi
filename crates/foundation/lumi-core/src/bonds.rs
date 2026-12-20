//! 主程序与设置中心共用同一把文件锁。调用方只能在后台线程访问。
use crate::{config::AppConfig, dpapi::protect};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io, time::SystemTime};

pub const TITLES: [&str; 5] = [
    "第一次打招呼",
    "第一次一起专注",
    "第一次等到网络恢复",
    "第一次收到夸奖",
    "第一次一起收工",
];
pub const LEVELS: [&str; 5] = ["初识", "熟悉", "朋友", "默契", "老搭档"];
pub const CARE_LABELS: [&str; 3] = ["久坐专注关心", "深夜休息关心", "下班收工关心"];

/// 用户偏好的互动方式（仅保存在本地加密档案或内存中，不记录输入内容）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchKind {
    Petting,
    Hold,
}

impl TouchKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Petting => "轻柔摸头",
            Self::Hold => "安静长按",
        }
    }
}

#[derive(Clone, Default, Serialize, Deserialize, Debug, PartialEq)]
pub struct Bond {
    days: u32,
    last: u32,
    pub first: [u32; 5],
    #[serde(default)]
    pub pet_count: u32,
    #[serde(default)]
    pub hold_count: u32,
    /// 3 类主动关心（0=久坐专注, 1=深夜, 2=收工）的跨重启忽略退避等级（0..=4）。
    #[serde(default)]
    pub care_backoff: [u8; 3],
}
impl Bond {
    pub fn days(&self) -> u32 {
        self.days
    }

    pub fn last_day(&self) -> u32 {
        self.last
    }

    pub fn level(&self) -> usize {
        self.level_for_style(1)
    }

    /// 不同人格倾向拥有不同的亲近成长节奏：
    /// 活泼/调皮熟得更快，温柔居中，害羞/克制慢热长情。
    pub fn level_for_style(&self, style: u8) -> usize {
        let n = self.first.iter().filter(|d| **d > 0).count();
        let thresholds = match style {
            3 | 5 => [1, 4, 10, 24],
            2 | 4 => [3, 7, 18, 35],
            _ => [2, 5, 14, 30],
        };
        thresholds
            .into_iter()
            .take(n)
            .take_while(|d| self.days >= *d)
            .count()
    }

    /// 计算 `today`（YYYYMMDD）距离上次互动日 `self.last` 的自然日差；无历史或日期无效时返回 0。
    pub fn days_since_last(&self, today: u32) -> u32 {
        if self.last == 0 || today <= self.last {
            return 0;
        }
        match (ymd_to_days(self.last), ymd_to_days(today)) {
            (Some(a), Some(b)) if b > a => (b - a) as u32,
            _ => 0,
        }
    }

    /// 识别用户更偏好的互动方式：至少累计 4 次且占比 >= 65%、领先至少 2 次。
    pub fn preferred_touch(&self) -> Option<TouchKind> {
        preferred_touch_from_counts(self.pet_count, self.hold_count)
    }

    fn record(&mut self, day: u32, kind: Option<usize>) {
        if day > self.last {
            self.last = day;
            self.days = self.days.saturating_add(1);
        }
        if let Some(k) = kind
            && self.first[k] == 0
        {
            self.first[k] = day;
        }
    }

    fn record_touch(&mut self, day: u32, touch: TouchKind) {
        if day > self.last {
            self.last = day;
            self.days = self.days.saturating_add(1);
        }
        match touch {
            TouchKind::Petting => self.pet_count = self.pet_count.saturating_add(1),
            TouchKind::Hold => self.hold_count = self.hold_count.saturating_add(1),
        }
    }
    pub fn review(&self) -> String {
        let mut out = format!("{} · 互动 {} 天", LEVELS[self.level()], self.days);
        if let Some(pref) = self.preferred_touch() {
            out.push_str(&format!("\n偏好互动：{}", pref.label()));
        }
        let muted: Vec<&str> = self
            .care_backoff
            .iter()
            .enumerate()
            .filter_map(|(i, &lvl)| (lvl >= 2).then_some(CARE_LABELS[i]))
            .collect();
        if !muted.is_empty() {
            out.push_str(&format!("\n已自动降频：{}", muted.join("、")));
        }
        for (i, date) in self.first.iter().enumerate() {
            if *date > 0 {
                out.push_str(&format!(
                    "\n{}-{:02}-{:02}  {}",
                    date / 10000,
                    date / 100 % 100,
                    date % 100,
                    TITLES[i]
                ));
            }
        }
        out
    }
}

/// 统一的互动方式偏好判定：总次数 >= 4，且占优方 >= 65% 并领先至少 2 次。
pub fn preferred_touch_from_counts(pet: u32, hold: u32) -> Option<TouchKind> {
    let total = pet.saturating_add(hold);
    if total < 4 {
        return None;
    }
    if pet >= hold.saturating_add(2) && pet.saturating_mul(100) >= total.saturating_mul(65) {
        Some(TouchKind::Petting)
    } else if hold >= pet.saturating_add(2) && hold.saturating_mul(100) >= total.saturating_mul(65)
    {
        Some(TouchKind::Hold)
    } else {
        None
    }
}

/// Howard Hinnant 算法将 YYYYMMDD 转为连续公历天数，仅用于本地计算离别天数。
fn ymd_to_days(ymd: u32) -> Option<i64> {
    let y = (ymd / 10000) as i64;
    let m = (ymd / 100 % 100) as i64;
    let d = (ymd % 100) as i64;
    if !(1970..=9999).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = m + if m > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

pub enum Action {
    Read,
    Record(u32, Option<usize>, SystemTime),
    RecordTouch(u32, TouchKind, SystemTime),
    SetCareBackoff(usize, u8, SystemTime),
    Forget(usize),
    Clear,
    ClearAll,
}
#[derive(Default, Serialize, Deserialize)]
struct Archive {
    people: BTreeMap<String, Bond>,
    // 删除前已排队的写入必须失效，不能用旧快照覆盖设置中心的修改。
    cleared: Option<SystemTime>,
}
pub fn update(id: &str, action: Action) -> io::Result<Bond> {
    let dir = AppConfig::data_dir().join("companion");
    fs::create_dir_all(&dir)?;
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("bonds.lock"))?;
    lock.lock()?;
    let path = dir.join("bonds.bin");
    let mut data: Archive = match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&protect(&bytes, false).map_err(io::Error::other)?)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Archive::default(),
        Err(e) => return Err(e),
    };
    let mut b = data.people.get(id).cloned().unwrap_or_default();
    match action {
        Action::Read => return Ok(b),
        Action::Record(day, k, at) => {
            if data.cleared.is_some_and(|t| at <= t) || k.is_some_and(|v| v >= 5) {
                return Ok(b);
            }
            let old = b.clone();
            b.record(day, k);
            if b == old {
                return Ok(b);
            }
        }
        Action::RecordTouch(day, touch, at) => {
            if data.cleared.is_some_and(|t| at <= t) {
                return Ok(b);
            }
            b.record_touch(day, touch);
        }
        Action::SetCareBackoff(idx, level, at) if idx < 3 => {
            if data.cleared.is_some_and(|t| at <= t) {
                return Ok(b);
            }
            let clamped = level.min(4);
            if b.care_backoff[idx] == clamped {
                return Ok(b);
            }
            b.care_backoff[idx] = clamped;
        }
        Action::Forget(k) if k < 5 => {
            b.first[k] = 0;
            data.cleared = Some(SystemTime::now());
        }
        Action::Clear | Action::ClearAll => {
            if matches!(action, Action::ClearAll) {
                data.people.clear();
            }
            data.cleared = Some(SystemTime::now());
            b = Bond::default();
        }
        _ => return Err(io::ErrorKind::InvalidInput.into()),
    }
    if b == Bond::default() {
        data.people.remove(id);
    } else {
        data.people.insert(id.into(), b.clone());
    }
    AppConfig::atomic_write(
        &path,
        &protect(&serde_json::to_vec(&data)?, true).map_err(io::Error::other)?,
    )?;
    Ok(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn days_do_not_farm_or_decay() {
        let mut b = Bond::default();
        for d in 1..=30 {
            b.record(d, Some(d as usize % 5));
            b.record(d, None);
        }
        b.record(1, None);
        assert_eq!((b.days, b.level()), (30, 4));
        b.first = [0; 5];
        assert_eq!(b.level(), 0);
    }

    #[test]
    fn legacy_bond_json_deserializes_with_default_touch_counts() {
        let legacy = r#"{"days":6,"last":20261215,"first":[20261201,20261202,0,0,0]}"#;
        let b: Bond = serde_json::from_str(legacy).unwrap();
        assert_eq!(b.days(), 6);
        assert_eq!(b.last_day(), 20261215);
        assert_eq!(b.pet_count, 0);
        assert_eq!(b.hold_count, 0);
        assert_eq!(b.preferred_touch(), None);
        assert_eq!(b.days_since_last(20261220), 5);
        assert_eq!(b.days_since_last(20261215), 0);
    }

    #[test]
    fn style_pacing_and_touch_preference_work_independently() {
        let mut b = Bond::default();
        for d in 1..=5 {
            b.record(20261200 + d, Some((d as usize - 1) % 5));
        }
        // 第 5 天：活泼/调皮(3/5) 已达朋友(2)，温柔(1) 已达朋友(2)，害羞/克制(2/4) 还在熟悉(1)
        assert_eq!(b.level_for_style(3), 2);
        assert_eq!(b.level_for_style(1), 2);
        assert_eq!(b.level_for_style(2), 1);
        assert_eq!(b.level_for_style(4), 1);

        // 偏好判定：需要 >= 4 次且占优 >= 65%
        b.record_touch(20261205, TouchKind::Petting);
        b.record_touch(20261205, TouchKind::Petting);
        b.record_touch(20261205, TouchKind::Petting);
        assert_eq!(b.preferred_touch(), None);
        b.record_touch(20261205, TouchKind::Hold);
        assert_eq!(b.preferred_touch(), Some(TouchKind::Petting));
        // 换成长按主导
        for _ in 0..7 {
            b.record_touch(20261206, TouchKind::Hold);
        }
        assert_eq!(b.preferred_touch(), Some(TouchKind::Hold));
    }

    #[test]
    fn days_since_last_handles_month_and_year_boundaries() {
        let mut b = Bond::default();
        b.record(20261230, Some(0));
        assert_eq!(b.days_since_last(20270102), 3);
        assert_eq!(b.days_since_last(20261229), 0);
    }
}
