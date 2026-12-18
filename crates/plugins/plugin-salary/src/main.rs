#![windows_subsystem = "windows"]

mod dashboard;
use std::io;

use chrono::{Datelike, Duration, Local, NaiveDate, NaiveDateTime, Timelike, Weekday};
use lumi_sdk::{
    PluginConfig,
    data_plugin::{self, DataPlugin, Outputs, card, preview},
    invalid,
    slots::{MetricContent, MetricRate, SlotAction, SlotContent},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum SalaryUnit {
    #[default]
    Second,
    Minute,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum DisplayMode {
    #[default]
    Daily,
    Monthly,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum OvertimePayMode {
    #[default]
    Multiplier,
    BaseSalary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DateRule {
    Exact(NaiveDate),
    ExactRange(NaiveDate, NaiveDate),
    MonthDay(u32, u32),
    MonthDayRange((u32, u32), (u32, u32)),
}

impl DateRule {
    fn matches(self, date: NaiveDate) -> bool {
        match self {
            Self::Exact(target) => date == target,
            Self::ExactRange(start, end) => date >= start && date <= end,
            Self::MonthDay(m, d) => date.month() == m && date.day() == d,
            Self::MonthDayRange(start, end) => {
                let current = (date.month(), date.day());
                if start <= end {
                    current >= start && current <= end
                } else {
                    current >= start || current <= end
                }
            }
        }
    }
}

fn parse_month_day(token: &str) -> Option<(u32, u32)> {
    let (m_str, d_str) = token.split_once('-')?;
    if m_str.len() != 2 || d_str.len() != 2 {
        return None;
    }
    let m: u32 = m_str.parse().ok()?;
    let d: u32 = d_str.parse().ok()?;
    // 使用闰年 2024 校验月日合法性，允许 02-29
    NaiveDate::from_ymd_opt(2024, m, d)?;
    Some((m, d))
}

fn parse_date_rules(input: &str) -> io::Result<Vec<DateRule>> {
    let mut rules = Vec::new();
    for raw in input.split([',', '，', ';', '；', '\n', '\r']) {
        let token = raw.trim();
        if token.is_empty() {
            continue;
        }
        let range_parts = token.split_once("..").or_else(|| token.split_once('~'));

        if let Some((left, right)) = range_parts {
            let left = left.trim();
            let right = right.trim();
            if let (Ok(start), Ok(end)) = (
                NaiveDate::parse_from_str(left, "%Y-%m-%d"),
                NaiveDate::parse_from_str(right, "%Y-%m-%d"),
            ) {
                if start > end {
                    return Err(invalid(format!("日期区间起始晚于结束：{token}")));
                }
                rules.push(DateRule::ExactRange(start, end));
            } else if let (Some(start), Some(end)) = (parse_month_day(left), parse_month_day(right))
            {
                rules.push(DateRule::MonthDayRange(start, end));
            } else {
                return Err(invalid(format!(
                    "日期区间格式无效：{token}（请使用 YYYY-MM-DD..YYYY-MM-DD 或 MM-DD..MM-DD）"
                )));
            }
        } else if let Ok(date) = NaiveDate::parse_from_str(token, "%Y-%m-%d") {
            rules.push(DateRule::Exact(date));
        } else if let Some((m, d)) = parse_month_day(token) {
            rules.push(DateRule::MonthDay(m, d));
        } else {
            return Err(invalid(format!(
                "日期格式无效：{token}（请使用 YYYY-MM-DD 或 MM-DD）"
            )));
        }
    }
    Ok(rules)
}

fn is_builtin_statutory_holiday(date: NaiveDate) -> bool {
    matches!((date.month(), date.day()), (1, 1) | (5, 1) | (10, 1..=3))
}

fn days_in_month(year: i32, month: u32) -> u32 {
    let next = if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)
    };
    next.and_then(|d| d.pred_opt())
        .map(|d| d.day())
        .unwrap_or(30)
}

fn format_clock(seconds: u32) -> String {
    let minutes = seconds.div_ceil(60);
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct SalaryConfig {
    payday: u32,
    weekend_mode: WeekendMode,
    working_saturday: String,
    overtime_dates: String,
    enabled: bool,
    monthly_pay: f64,
    display_mode: DisplayMode,
    monthly_auto_paid_days: bool,
    paid_days: f64,
    work_minutes: u32,
    start_minute: u32,
    break_enabled: bool,
    break_start: String,
    break_end: String,
    unit: SalaryUnit,
    show_compact: bool,
    circuit_breaker_enabled: bool,
    circuit_breaker_grace_minutes: u32,
    overtime_hours: f64,
    overtime_pay_mode: OvertimePayMode,
    overtime_multiplier: f64,
    skip_weekends: bool,
    skip_statutory_holidays: bool,
    holiday_dates: String,
    workday_overrides: String,
    holiday_message: String,
}

impl Default for SalaryConfig {
    fn default() -> Self {
        Self {
            payday: 15,
            weekend_mode: WeekendMode::Double,
            working_saturday: "2026-01-03".into(),
            overtime_dates: String::new(),
            enabled: false,
            monthly_pay: 0.0,
            display_mode: DisplayMode::Daily,
            monthly_auto_paid_days: true,
            paid_days: 21.75,
            work_minutes: 480,
            start_minute: 540,
            break_enabled: false,
            break_start: "12:00".into(),
            break_end: "13:00".into(),
            unit: SalaryUnit::Second,
            show_compact: false,
            circuit_breaker_enabled: true,
            circuit_breaker_grace_minutes: 60,
            overtime_hours: 0.0,
            overtime_pay_mode: OvertimePayMode::Multiplier,
            overtime_multiplier: 1.5,
            skip_weekends: true,
            skip_statutory_holidays: true,
            holiday_dates: String::new(),
            workday_overrides: String::new(),
            holiday_message: "放假充电中".into(),
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum WeekendMode {
    #[default]
    Double,
    Single,
    Alternate,
}

#[derive(Debug, Clone, Default)]
struct ParsedCalendar {
    saturday: Option<NaiveDate>,
    overtime: std::collections::BTreeMap<NaiveDate, u32>,
    holidays: Vec<DateRule>,
    workdays: Vec<DateRule>,
    // 仅缓存一个月，每位对应一天。配置变更会整体替换日历。
    month: std::cell::Cell<Option<MonthMask>>,
}

#[derive(Debug, Clone, Copy)]
struct MonthMask {
    year: i32,
    month: u32,
    weekends: bool,
    mode: WeekendMode,
    fixed: bool,
    bits: u32,
}

impl SalaryConfig {
    fn from_payload(mut payload: PluginConfig) -> io::Result<(Self, ParsedCalendar)> {
        for (key, min, max) in [
            ("payday", 1.0, 31.0),
            ("work_minutes", 1.0, 1440.0),
            ("start_minute", 0.0, 1439.0),
            ("circuit_breaker_grace_minutes", 0.0, 720.0),
        ] {
            if let Some(field) = payload.values.get_mut(key)
                && let Some(value) = field
                    .as_f64()
                    .filter(|v| v.fract() == 0.0 && (min..=max).contains(v))
            {
                *field = Value::from(value as u32);
            }
        }

        let config: Self = serde_json::from_value(Value::Object(payload.values))?;
        let overtime_secs = config.overtime_seconds();
        let total_work_secs = config
            .work_minutes
            .saturating_mul(60)
            .saturating_add(overtime_secs);

        if !config.monthly_pay.is_finite()
            || !(0.0..=100_000_000.0).contains(&config.monthly_pay)
            || !config.paid_days.is_finite()
            || !(1.0..=31.0).contains(&config.paid_days)
            || !(1..=31).contains(&config.payday)
            || !(1..=1440).contains(&config.work_minutes)
            || config.start_minute >= 1440
            || config.circuit_breaker_grace_minutes > 720
            || !config.overtime_hours.is_finite()
            || !(0.0..=12.0).contains(&config.overtime_hours)
            || !config.overtime_multiplier.is_finite()
            || !(1.0..=5.0).contains(&config.overtime_multiplier)
            || total_work_secs > 24 * 3600
        {
            return Err(invalid("薪资、工时或加班参数超出有效范围"));
        }

        config.break_window()?;
        let saturday = if config.skip_weekends && config.weekend_mode == WeekendMode::Alternate {
            Some(
                NaiveDate::parse_from_str(config.working_saturday.trim(), "%Y-%m-%d")
                    .ok()
                    .filter(|day| day.weekday() == Weekday::Sat)
                    .ok_or_else(|| invalid("大小周基准须是有效的周六，格式 YYYY-MM-DD"))?,
            )
        } else {
            None
        };
        let mut overtime = std::collections::BTreeMap::new();
        for entry in config
            .overtime_dates
            .split([',', '，', ';', '；', '\n'])
            .map(str::trim)
            .filter(|v| !v.is_empty())
        {
            let (day, hours) = entry
                .split_once('=')
                .ok_or_else(|| invalid("单日加班格式为 YYYY-MM-DD=小时"))?;
            let date = NaiveDate::parse_from_str(day.trim(), "%Y-%m-%d")
                .map_err(|_| invalid("加班日期无效"))?;
            let hours = hours
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|v| (0.0..=12.0).contains(v))
                .ok_or_else(|| invalid("单日加班应为 0 至 12 小时"))?;
            let secs = (hours * 3600.0).round() as u32;
            if secs + config.work_minutes * 60 > 86400 || overtime.insert(date, secs).is_some() {
                return Err(invalid("加班日期重复或班次超过 24 小时"));
            }
        }
        let calendar = ParsedCalendar {
            saturday,
            overtime,
            holidays: parse_date_rules(&config.holiday_dates)?,
            workdays: parse_date_rules(&config.workday_overrides)?,
            ..Default::default()
        };
        Ok((config, calendar))
    }

    fn is_active(&self) -> bool {
        self.enabled && self.monthly_pay > 0.0
    }

    fn overtime_seconds(&self) -> u32 {
        (self.overtime_hours * 3600.0).round().max(0.0) as u32
    }

    fn is_holiday(&self, date: NaiveDate, calendar: &ParsedCalendar) -> bool {
        if calendar.workdays.iter().any(|r| r.matches(date)) {
            return false;
        }
        if calendar.holidays.iter().any(|r| r.matches(date)) {
            return true;
        }
        if self.skip_statutory_holidays && is_builtin_statutory_holiday(date) {
            return true;
        }
        self.skip_weekends
            && match date.weekday() {
                Weekday::Sun => true,
                Weekday::Sat => match self.weekend_mode {
                    WeekendMode::Double => true,
                    WeekendMode::Single => false,
                    // 以绝对日差跨年计算，避免第 53 周导致大小周错位。
                    WeekendMode::Alternate => calendar
                        .saturday
                        .is_none_or(|anchor| (date - anchor).num_days() % 14 != 0),
                },
                _ => false,
            }
    }

    fn workday_mask(&self, year: i32, month: u32, calendar: &ParsedCalendar) -> u32 {
        if let Some(mask) = calendar.month.get()
            && mask.year == year
            && mask.month == month
            && mask.mode == self.weekend_mode
            && mask.weekends == self.skip_weekends
            && mask.fixed == self.skip_statutory_holidays
        {
            return mask.bits;
        }
        let mut bits = 0;
        for day in 1..=days_in_month(year, month) {
            if let Some(date) = NaiveDate::from_ymd_opt(year, month, day)
                && !self.is_holiday(date, calendar)
            {
                bits |= 1 << (day - 1);
            }
        }
        calendar.month.set(Some(MonthMask {
            year,
            month,
            weekends: self.skip_weekends,
            mode: self.weekend_mode,
            fixed: self.skip_statutory_holidays,
            bits,
        }));
        bits
    }

    fn effective_paid_days(&self, year: i32, month: u32, calendar: &ParsedCalendar) -> f64 {
        if self.monthly_auto_paid_days {
            let days = self.workday_mask(year, month, calendar).count_ones();
            if days > 0 {
                return f64::from(days);
            }
        }
        self.paid_days
    }

    // 转成相对班次开始的秒数，跨午夜仍用同一条时间轴。
    fn break_window(&self) -> io::Result<(u32, u32)> {
        if !self.break_enabled {
            return Ok((0, 0));
        }
        let offset = |text: &str| -> io::Result<u32> {
            let clock = chrono::NaiveTime::parse_from_str(text, "%H:%M")
                .map_err(|_| invalid("午休时间格式应为 HH:MM"))?;
            Ok((clock.num_seconds_from_midnight() + 86400 - self.start_minute * 60) % 86400)
        };
        let start = offset(&self.break_start)?;
        let end = offset(&self.break_end)?;
        let span = self.work_minutes * 60;
        if start >= end || end > span || end - start == span {
            return Err(invalid("午休须在班次内，且需保留有效工时"));
        }
        Ok((start, end))
    }

    // 按当前排班回算本月已完成班次，休息日和开工前使用同一口径。
    fn prior_income(
        &self,
        date: NaiveDate,
        calendar: &ParsedCalendar,
        daily: f64,
        paid_seconds: u32,
    ) -> f64 {
        if self.display_mode == DisplayMode::Daily {
            return 0.0;
        }
        self.completed_income(date, calendar, daily, paid_seconds)
    }

    fn completed_income(
        &self,
        date: NaiveDate,
        calendar: &ParsedCalendar,
        daily: f64,
        paid_seconds: u32,
    ) -> f64 {
        let mask =
            self.workday_mask(date.year(), date.month(), calendar) & ((1u32 << date.day0()) - 1);
        self.mask_income(date, calendar, mask, daily, paid_seconds)
    }

    fn mask_income(
        &self,
        date: NaiveDate,
        calendar: &ParsedCalendar,
        mask: u32,
        daily: f64,
        paid_seconds: u32,
    ) -> f64 {
        let days = mask.count_ones();
        let default = self.overtime_seconds();
        let mut seconds = days * default;
        if let Some(first) = date.with_day(1)
            && let Some(last) = date.with_day(days_in_month(date.year(), date.month()))
        {
            for (day, &actual) in calendar.overtime.range(first..=last) {
                if mask & (1 << day.day0()) != 0 {
                    seconds = seconds - default + actual;
                }
            }
        }
        f64::from(days) * daily + self.overtime_pay(daily / f64::from(paid_seconds), seconds)
    }

    fn overtime_on(&self, date: NaiveDate, calendar: &ParsedCalendar) -> u32 {
        calendar
            .overtime
            .get(&date)
            .copied()
            .unwrap_or_else(|| self.overtime_seconds())
    }

    fn shift_date(&self, now: NaiveDateTime, calendar: &ParsedCalendar) -> NaiveDate {
        let date = now.date();
        let clock = now.num_seconds_from_midnight();
        let start = self.start_minute * 60;
        if clock < start
            && let Some(prev) = date.pred_opt()
            && !self.is_holiday(prev, calendar)
            && 86400 + clock - start
                < (self.work_minutes + self.circuit_breaker_grace_minutes) * 60
                    + self.overtime_on(prev, calendar)
        {
            return prev;
        }
        date
    }

    fn overtime_pay(&self, per_second: f64, seconds: u32) -> f64 {
        match self.overtime_pay_mode {
            OvertimePayMode::BaseSalary => 0.0,
            OvertimePayMode::Multiplier => {
                per_second * self.overtime_multiplier * f64::from(seconds)
            }
        }
    }

    // 使用现有指标标题传递统计口径，搭子无需读取插件的私有配置。
    fn income_title(&self) -> String {
        match self.display_mode {
            DisplayMode::Daily => "今日收入",
            DisplayMode::Monthly => "本月收入",
        }
        .into()
    }

    fn build_metric(
        &self,
        now: NaiveDateTime,
        calendar: &ParsedCalendar,
        config_revision: u64,
    ) -> Option<MetricContent> {
        if !self.is_active() {
            return None;
        }

        let (pause_start, pause_end) = self.break_window().ok()?;
        let pause = pause_end - pause_start;
        let span = self.work_minutes * 60;
        let work_secs = span - pause;
        let shift = self.shift_date(now, calendar);
        let overtime_secs = self.overtime_on(shift, calendar);
        let total_work_secs = span + overtime_secs;
        let grace_secs = self.circuit_breaker_grace_minutes * 60;

        let today = now.date();
        let start_offset = Duration::seconds(i64::from(self.start_minute) * 60);
        let today_start = today.and_hms_opt(0, 0, 0)? + start_offset;

        let (shift_date, elapsed) = if shift != today {
            let start = shift.and_hms_opt(0, 0, 0)? + start_offset;
            (shift, (now - start).num_seconds() as u32)
        } else {
            // 节假日直接展示休假文案，不计薪、不触发工时熔断
            if self.is_holiday(today, calendar) {
                let paid_days = self.effective_paid_days(today.year(), today.month(), calendar);
                let daily_pay = self.monthly_pay / paid_days;
                let value = self.prior_income(today, calendar, daily_pay, work_secs);
                let msg = if self.holiday_message.trim().is_empty() {
                    "放假充电中"
                } else {
                    self.holiday_message.trim()
                };
                return Some(MetricContent {
                    title: self.income_title(),
                    detail: preview(msg, 128),
                    value,
                    unit: "元".into(),
                    rate: None,
                    progress: None,
                    show_compact: false,
                    revision: config_revision,
                });
            }

            if now < today_start {
                if self.circuit_breaker_enabled {
                    return None;
                }
                let wait_secs = (today_start - now).num_seconds().max(0) as u32;
                let paid_days = self.effective_paid_days(today.year(), today.month(), calendar);
                let daily_pay = self.monthly_pay / paid_days;
                let base_value = self.prior_income(today, calendar, daily_pay, work_secs);
                return Some(MetricContent {
                    title: self.income_title(),
                    detail: preview(&format!("距上班 {}", format_clock(wait_secs)), 128),
                    value: base_value,
                    unit: "元".into(),
                    rate: None,
                    progress: Some(0.0),
                    show_compact: self.show_compact,
                    revision: config_revision,
                });
            }

            let elapsed = (now - today_start).num_seconds().max(0) as u32;
            if self.circuit_breaker_enabled && elapsed >= total_work_secs.saturating_add(grace_secs)
            {
                return None;
            }
            (today, elapsed)
        };

        // 计算有效班次内的薪资与状态
        let paid_days = self.effective_paid_days(shift_date.year(), shift_date.month(), calendar);
        let daily_pay = self.monthly_pay / paid_days;
        let base_per_second = daily_pay / f64::from(work_secs);
        let step = if self.unit == SalaryUnit::Minute {
            60
        } else {
            1
        };
        let worked = elapsed.min(total_work_secs) - elapsed.saturating_sub(pause_start).min(pause);
        let paid_total = work_secs + overtime_secs;

        let regular_worked = worked.min(work_secs);
        let ot_worked = worked.saturating_sub(work_secs);

        let regular_amount = if regular_worked == work_secs {
            daily_pay
        } else {
            base_per_second * f64::from(regular_worked / step * step)
        };

        let settled_ot = if ot_worked == overtime_secs {
            ot_worked
        } else {
            ot_worked / step * step
        };
        let total_amount = self.prior_income(shift_date, calendar, daily_pay, work_secs)
            + regular_amount
            + self.overtime_pay(base_per_second, settled_ot);

        let (status, rate) = if (pause_start..pause_end).contains(&elapsed) {
            (
                format!("午休中 距复工 {}", format_clock(pause_end - elapsed)),
                None,
            )
        } else if worked >= paid_total {
            let text = if overtime_secs > 0 {
                "加班已结束".into()
            } else {
                "已到下班时间".into()
            };
            (text, None)
        } else if elapsed >= span {
            let remain = format_clock(total_work_secs - elapsed);
            match self.overtime_pay_mode {
                OvertimePayMode::BaseSalary => (format!("加班中(原薪) 距下班 {remain}"), None),
                OvertimePayMode::Multiplier => (
                    format!("加班中({:.1}x) 距下班 {remain}", self.overtime_multiplier),
                    Some(MetricRate {
                        value: base_per_second * self.overtime_multiplier * f64::from(step),
                        interval_seconds: step,
                    }),
                ),
            }
        } else {
            let remain = format_clock(span - elapsed);
            let text = if overtime_secs > 0 {
                format!(
                    "距加班 {remain}（总剩 {}）",
                    format_clock(total_work_secs - elapsed)
                )
            } else {
                format!("距下班 {remain}")
            };
            (
                text,
                Some(MetricRate {
                    value: base_per_second * f64::from(step),
                    interval_seconds: step,
                }),
            )
        };

        let progress = (worked as f32 / paid_total as f32).clamp(0.0, 1.0);
        Some(MetricContent {
            title: self.income_title(),
            detail: preview(&status, 128),
            value: total_amount,
            unit: "元".into(),
            rate,
            progress: Some(progress),
            show_compact: self.show_compact,
            revision: config_revision,
        })
    }
}

#[derive(Default)]
struct SalaryPlugin {
    board: dashboard::Board,
    config: SalaryConfig,
    calendar: ParsedCalendar,
    last_bucket: Option<(NaiveDate, u32)>,
    force_refresh: bool,
    config_revision: u64,
}

impl DataPlugin for SalaryPlugin {
    fn configure(&mut self, config: PluginConfig) -> io::Result<()> {
        let revision = config.revision;
        let (parsed_config, parsed_calendar) = SalaryConfig::from_payload(config)?;
        self.board = dashboard::Board::load(&parsed_config)?;
        self.config = parsed_config;
        self.calendar = parsed_calendar;
        self.config_revision = revision;
        self.last_bucket = None;
        self.force_refresh = true;
        Ok(())
    }

    fn poll(&mut self, slots: &mut Outputs<'_>) -> io::Result<()> {
        if !self.config.is_active() {
            self.last_bucket = None;
            self.force_refresh = false;
            return slots.replace(std::iter::empty());
        }
        let now = Local::now().naive_local();
        let second = now.num_seconds_from_midnight();
        let bucket_tick = if self.board.minute_updates() {
            second / 60 * 60
        } else {
            second
        };
        let bucket = (now.date(), bucket_tick);
        if !self.force_refresh && self.last_bucket == Some(bucket) {
            return Ok(());
        }
        self.last_bucket = Some(bucket);
        self.force_refresh = false;
        slots.replace(
            self.board
                .cards(now, &self.config, &self.calendar, self.config_revision),
        )
    }

    fn action(&mut self, action: SlotAction) -> io::Result<()> {
        self.board.act(
            &action,
            Local::now().naive_local(),
            &self.config,
            &self.calendar,
        )?;
        self.force_refresh = true;
        Ok(())
    }
}

fn main() -> io::Result<()> {
    if let Some(expected) = std::env::args().nth(1)
        && let Some(version) = expected.strip_prefix("--check-version=")
    {
        return if version == env!("CARGO_PKG_VERSION") {
            Ok(())
        } else {
            Err(invalid(
                "salary plugin executable and manifest versions differ",
            ))
        };
    }
    data_plugin::run("salary", SalaryPlugin::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_sdk::Manifest;

    fn dt(y: i32, m: u32, d: u32, hh: u32, mm: u32, ss: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, m, d)
            .unwrap()
            .and_hms_opt(hh, mm, ss)
            .unwrap()
    }

    #[test]
    fn manifest_is_valid_and_parses_default_salary_config() {
        let manifest: Manifest = serde_json::from_str(include_str!("../manifest.json")).unwrap();
        manifest.validate().unwrap();
        assert_eq!(manifest.id, "salary");
        assert_eq!(manifest.slots.len(), 6);
        let values = manifest.config_values(Default::default()).unwrap();
        let (config, _) = SalaryConfig::from_payload(PluginConfig {
            schema_version: 1,
            revision: 0,
            values,
        })
        .unwrap();
        assert!(!config.is_active());
        assert!(config.circuit_breaker_enabled);
        assert_eq!(config.circuit_breaker_grace_minutes, 60);
        assert!(config.monthly_auto_paid_days);
    }

    #[test]
    fn circuit_breaker_hides_before_shift_and_one_hour_after_off_work() {
        let config = SalaryConfig {
            enabled: true,
            monthly_pay: 20_000.0,
            monthly_auto_paid_days: false,
            paid_days: 20.0,
            work_minutes: 480,
            start_minute: 540, // 09:00 ~ 17:00
            circuit_breaker_enabled: true,
            circuit_breaker_grace_minutes: 60,
            ..SalaryConfig::default()
        };
        let cal = ParsedCalendar::default();

        // 2026-12-10 周四：上班前隐藏
        assert!(
            config
                .build_metric(dt(2026, 12, 10, 8, 59, 59), &cal, 1)
                .is_none()
        );
        // 上班中正常显示
        let working = config
            .build_metric(dt(2026, 12, 10, 13, 0, 0), &cal, 1)
            .unwrap();
        assert_eq!(working.title, "今日收入");
        let monthly = SalaryConfig {
            display_mode: DisplayMode::Monthly,
            ..config.clone()
        };
        let summary = monthly
            .build_metric(dt(2026, 12, 10, 13, 0, 0), &cal, 1)
            .unwrap();
        assert_eq!(summary.title, "本月收入");
        assert!(summary.value > working.value);
        assert_eq!(summary.progress, working.progress);
        assert_eq!(working.value, 500.0);
        assert!(working.rate.is_some());
        // 下班后 59 分 59 秒仍显示最终金额但停止跳动
        let grace = config
            .build_metric(dt(2026, 12, 10, 17, 59, 59), &cal, 1)
            .unwrap();
        assert_eq!(grace.value, 1000.0);
        assert!(grace.rate.is_none());
        assert_eq!(grace.detail, "已到下班时间");
        // 下班后满 1 小时（18:00:00）立即熔断隐藏
        assert!(
            config
                .build_metric(dt(2026, 12, 10, 18, 0, 0), &cal, 1)
                .is_none()
        );
    }

    #[test]
    fn overtime_supports_multiplier_and_base_salary_modes() {
        let cal = ParsedCalendar::default();
        // 日薪 800（时薪 100），09:00 ~ 17:00 + 2 小时加班（至 19:00）
        let mut config = SalaryConfig {
            enabled: true,
            monthly_pay: 16_000.0,
            monthly_auto_paid_days: false,
            paid_days: 20.0,
            work_minutes: 480,
            start_minute: 540,
            overtime_hours: 2.0,
            overtime_pay_mode: OvertimePayMode::Multiplier,
            overtime_multiplier: 1.5,
            circuit_breaker_enabled: true,
            circuit_breaker_grace_minutes: 60,
            ..SalaryConfig::default()
        };

        // 18:00：已加班 1 小时，1.5x 时薪 = 800 + 150 = 950
        let ot_mult = config
            .build_metric(dt(2026, 12, 10, 18, 0, 0), &cal, 1)
            .unwrap();
        assert!((ot_mult.value - 950.0).abs() < 1e-6);
        assert!(ot_mult.detail.contains("1.5x"));
        assert!(ot_mult.rate.is_some());
        // 熔断顺延至 20:00（19:00 + 1h）
        assert!(
            config
                .build_metric(dt(2026, 12, 10, 19, 30, 0), &cal, 1)
                .is_some()
        );
        assert!(
            config
                .build_metric(dt(2026, 12, 10, 20, 0, 0), &cal, 1)
                .is_none()
        );

        // 切换为原固定工资结算：金额保持 800 且停止跳动，但仍显示加班倒计时
        config.overtime_pay_mode = OvertimePayMode::BaseSalary;
        let ot_base = config
            .build_metric(dt(2026, 12, 10, 18, 0, 0), &cal, 1)
            .unwrap();
        assert!((ot_base.value - 800.0).abs() < 1e-6);
        assert!(ot_base.rate.is_none());
        assert!(ot_base.detail.contains("原薪"));
    }

    #[test]
    fn holidays_and_custom_date_overrides_update_monthly_paid_days() {
        let config = SalaryConfig {
            enabled: true,
            monthly_pay: 23_000.0,
            monthly_auto_paid_days: true,
            skip_weekends: true,
            skip_statutory_holidays: true,
            holiday_dates: "2026-12-25".into(),
            workday_overrides: "2026-12-12".into(), // 周六调休补班
            holiday_message: "放假充电中".into(),
            ..SalaryConfig::default()
        };
        let cal = ParsedCalendar {
            holidays: parse_date_rules(&config.holiday_dates).unwrap(),
            workdays: parse_date_rules(&config.workday_overrides).unwrap(),
            ..Default::default()
        };

        // 2026年12月共23个周一~周五；减去 12-25 自定义休假，加上 12-12 周六补班 => 仍为 23 天
        assert_eq!(config.effective_paid_days(2026, 12, &cal), 23.0);

        // 12-12 虽然是周六，但在 workday_overrides 中，按工作日正常计薪
        let makeup = config
            .build_metric(dt(2026, 12, 12, 13, 0, 0), &cal, 1)
            .unwrap();
        assert!((makeup.value - 500.0).abs() < 1e-6);
        assert!(makeup.rate.is_some());

        // 12-13 周日：显示放假充电中，不计算
        let sunday = config
            .build_metric(dt(2026, 12, 13, 13, 0, 0), &cal, 1)
            .unwrap();
        assert_eq!(sunday.value, 0.0);
        assert_eq!(sunday.detail, "放假充电中");
        assert!(sunday.rate.is_none());

        // 12-25 自定义休假：即使在上班时间也不计算
        let custom_holiday = config
            .build_metric(dt(2026, 12, 25, 10, 0, 0), &cal, 1)
            .unwrap();
        assert_eq!(custom_holiday.value, 0.0);
        assert_eq!(custom_holiday.detail, "放假充电中");
        assert!(custom_holiday.rate.is_none());
    }

    #[test]
    fn overnight_shift_completes_before_switching_to_weekend_holiday() {
        let config = SalaryConfig {
            enabled: true,
            monthly_pay: 12_000.0,
            monthly_auto_paid_days: false,
            paid_days: 20.0,
            work_minutes: 480,
            start_minute: 22 * 60, // 22:00 ~ 次日 06:00
            circuit_breaker_enabled: true,
            circuit_breaker_grace_minutes: 60,
            ..SalaryConfig::default()
        };
        let cal = ParsedCalendar::default();

        // 2026-12-11 周五 22:00 上班 -> 周六 02:00 仍在周五夜班内
        let mid_shift = config
            .build_metric(dt(2026, 12, 12, 2, 0, 0), &cal, 1)
            .unwrap();
        assert!((mid_shift.value - 300.0).abs() < 1e-6);
        assert!(mid_shift.rate.is_some());

        // 周六 07:00（夜班下班满 1 小时熔断后）切换为周六休假态
        let after_grace = config
            .build_metric(dt(2026, 12, 12, 7, 0, 0), &cal, 1)
            .unwrap();
        assert_eq!(after_grace.detail, "放假充电中");
        assert!(after_grace.rate.is_none());
    }

    #[test]
    fn lunch_freezes_pay_and_progress_but_preserves_daily_and_overtime_rates() {
        let config = SalaryConfig {
            enabled: true,
            monthly_pay: 16000.0,
            monthly_auto_paid_days: false,
            paid_days: 20.0,
            work_minutes: 540,
            break_enabled: true,
            overtime_hours: 1.0,
            ..Default::default()
        };
        let cal = ParsedCalendar::default();
        let at = |h, m| {
            config
                .build_metric(dt(2026, 12, 1, h, m, 0), &cal, 1)
                .unwrap()
        };
        assert_eq!(at(9, 0).detail, "距加班 09:00（总剩 10:00）");
        for minute in 0..60 {
            let lunch = at(12, minute);
            assert_eq!(lunch.value, 300.0);
            assert_eq!(lunch.progress, at(12, 0).progress);
            assert!(lunch.rate.is_none());
        }
        assert_eq!(at(12, 59).detail, "午休中 距复工 00:01");
        assert_eq!(at(13, 0).value, 300.0);
        assert!(at(13, 0).rate.is_some());
        assert_eq!(at(18, 0).value, 800.0);
        assert_eq!(at(19, 0).value, 950.0);
        assert_eq!(at(19, 0).progress, Some(1.0));
        assert!(
            config
                .build_metric(dt(2026, 12, 1, 20, 0, 0), &cal, 1)
                .is_none()
        );
    }

    #[test]
    fn monthly_overtime_survives_weekend_and_resets_next_month() {
        let config = SalaryConfig {
            enabled: true,
            monthly_pay: 800.0,
            monthly_auto_paid_days: false,
            paid_days: 1.0,
            display_mode: DisplayMode::Monthly,
            overtime_hours: 1.0,
            circuit_breaker_enabled: false,
            ..Default::default()
        };
        let cal = ParsedCalendar::default();
        let amount = |d, h| {
            config
                .build_metric(dt(2026, 12, d, h, 0, 0), &cal, 1)
                .unwrap()
                .value
        };
        assert_eq!(amount(4, 18), 3800.0);
        assert_eq!(amount(5, 12), 3800.0);
        assert_eq!(amount(7, 8), 3800.0);
        assert_eq!(amount(7, 9), 3800.0);
        assert_eq!(
            config
                .build_metric(dt(2027, 1, 1, 9, 0, 0), &cal, 1)
                .unwrap()
                .value,
            0.0
        );
    }

    #[test]
    fn midnight_pause_and_invalid_ranges() {
        let mut config = SalaryConfig {
            enabled: true,
            monthly_pay: 16000.0,
            monthly_auto_paid_days: false,
            paid_days: 20.0,
            start_minute: 21 * 60,
            work_minutes: 540,
            break_enabled: true,
            break_start: "23:30".into(),
            break_end: "00:30".into(),
            unit: SalaryUnit::Minute,
            ..Default::default()
        };
        let cal = ParsedCalendar::default();
        let midnight = config
            .build_metric(dt(2027, 1, 1, 0, 0, 0), &cal, 1)
            .unwrap();
        assert_eq!(midnight.value, 250.0);
        assert!(midnight.rate.is_none());
        assert_eq!(
            config
                .build_metric(dt(2027, 1, 1, 6, 0, 0), &cal, 1)
                .unwrap()
                .value,
            800.0
        );
        for (start, end) in [
            ("21:00", "06:00"),
            ("22:00", "22:00"),
            ("05:00", "07:00"),
            ("24:00", "01:00"),
        ] {
            config.break_start = start.into();
            config.break_end = end.into();
            assert!(config.break_window().is_err());
        }
    }
}
