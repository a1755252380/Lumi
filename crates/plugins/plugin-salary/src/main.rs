#![windows_subsystem = "windows"]

use std::io;

use lumi_sdk::{
    PluginConfig,
    data_plugin::{self, DataPlugin, Outputs, card, preview},
    invalid,
    slots::{MetricContent, MetricRate, SlotAction, SlotContent},
};
use chrono::{Datelike, Duration, Local, NaiveDate, NaiveDateTime, Timelike, Weekday};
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
    for raw in input.split(|c: char| matches!(c, ',' | '，' | ';' | '；' | '\n' | '\r')) {
        let token = raw.trim();
        if token.is_empty() {
            continue;
        }
        let range_parts = token
            .split_once("..")
            .or_else(|| token.split_once('~'));

        if let Some((left, right)) = range_parts {
            let left = left.trim();
            let right = right.trim();
            if let (Ok(start), Ok(end)) = (
                NaiveDate::parse_from_str(left, "%Y-%m-%d"),
                NaiveDate::parse_from_str(right, "%Y-%m-%d"),
            ) {
                if start > end {
                    return Err(invalid(&format!("日期区间起始晚于结束：{token}")));
                }
                rules.push(DateRule::ExactRange(start, end));
            } else if let (Some(start), Some(end)) =
                (parse_month_day(left), parse_month_day(right))
            {
                rules.push(DateRule::MonthDayRange(start, end));
            } else {
                return Err(invalid(&format!(
                    "日期区间格式无效：{token}（请使用 YYYY-MM-DD..YYYY-MM-DD 或 MM-DD..MM-DD）"
                )));
            }
        } else if let Ok(date) = NaiveDate::parse_from_str(token, "%Y-%m-%d") {
            rules.push(DateRule::Exact(date));
        } else if let Some((m, d)) = parse_month_day(token) {
            rules.push(DateRule::MonthDay(m, d));
        } else {
            return Err(invalid(&format!(
                "日期格式无效：{token}（请使用 YYYY-MM-DD 或 MM-DD）"
            )));
        }
    }
    Ok(rules)
}

fn is_builtin_statutory_holiday(date: NaiveDate) -> bool {
    matches!(
        (date.month(), date.day()),
        (1, 1) | (5, 1) | (10, 1..=3)
    )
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
    enabled: bool,
    monthly_pay: f64,
    display_mode: DisplayMode,
    monthly_auto_paid_days: bool,
    paid_days: f64,
    work_minutes: u32,
    start_minute: u32,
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
            enabled: false,
            monthly_pay: 0.0,
            display_mode: DisplayMode::Daily,
            monthly_auto_paid_days: true,
            paid_days: 21.75,
            work_minutes: 480,
            start_minute: 540,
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

#[derive(Debug, Clone, Default)]
struct ParsedCalendar {
    holidays: Vec<DateRule>,
    workdays: Vec<DateRule>,
}

impl SalaryConfig {
    fn from_payload(mut payload: PluginConfig) -> io::Result<(Self, ParsedCalendar)> {
        for (key, min, max) in [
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
        let total_work_secs = config.work_minutes.saturating_mul(60).saturating_add(overtime_secs);

        if !config.monthly_pay.is_finite()
            || !(0.0..=100_000_000.0).contains(&config.monthly_pay)
            || !config.paid_days.is_finite()
            || !(1.0..=31.0).contains(&config.paid_days)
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

        let calendar = ParsedCalendar {
            holidays: parse_date_rules(&config.holiday_dates)?,
            workdays: parse_date_rules(&config.workday_overrides)?,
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
        if self.skip_weekends && matches!(date.weekday(), Weekday::Sat | Weekday::Sun) {
            return true;
        }
        false
    }

    fn effective_paid_days(&self, year: i32, month: u32, calendar: &ParsedCalendar) -> f64 {
        if !self.monthly_auto_paid_days {
            return self.paid_days;
        }
        let mut workdays = 0u32;
        for day in 1..=days_in_month(year, month) {
            if let Some(date) = NaiveDate::from_ymd_opt(year, month, day)
                && !self.is_holiday(date, calendar)
            {
                workdays += 1;
            }
        }
        if workdays == 0 {
            self.paid_days
        } else {
            f64::from(workdays)
        }
    }

    fn completed_workdays_before(&self, date: NaiveDate, calendar: &ParsedCalendar) -> u32 {
        let mut count = 0u32;
        for day in 1..date.day() {
            if let Some(d) = NaiveDate::from_ymd_opt(date.year(), date.month(), day)
                && !self.is_holiday(d, calendar)
            {
                count += 1;
            }
        }
        count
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

        let work_secs = self.work_minutes * 60;
        let overtime_secs = self.overtime_seconds();
        let total_work_secs = work_secs + overtime_secs;
        let grace_secs = self.circuit_breaker_grace_minutes * 60;

        let today = now.date();
        let start_offset = Duration::seconds(i64::from(self.start_minute) * 60);
        let today_start = today.and_hms_opt(0, 0, 0)? + start_offset;

        // 1. 先检查是否处于昨日跨夜班次（含加班与下班后缓冲期）
        let mut active_shift: Option<(NaiveDate, u32)> = None;
        if now < today_start
            && let Some(yesterday) = today.pred_opt()
            && !self.is_holiday(yesterday, calendar)
        {
            let yesterday_start = yesterday.and_hms_opt(0, 0, 0)? + start_offset;
            let elapsed_y = (now - yesterday_start).num_seconds();
            if elapsed_y >= 0 && (elapsed_y as u32) < total_work_secs.saturating_add(grace_secs) {
                active_shift = Some((yesterday, elapsed_y as u32));
            }
        }

        // 2. 若无跨夜班次，按今日日期处理
        if active_shift.is_none() {
            // 节假日直接展示休假文案，不计薪、不触发工时熔断
            if self.is_holiday(today, calendar) {
                let paid_days = self.effective_paid_days(today.year(), today.month(), calendar);
                let daily_pay = self.monthly_pay / paid_days;
                let value = match self.display_mode {
                    DisplayMode::Daily => 0.0,
                    DisplayMode::Monthly => {
                        let prior = self.completed_workdays_before(today, calendar);
                        (f64::from(prior) * daily_pay).min(self.monthly_pay)
                    }
                };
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
                let base_value = match self.display_mode {
                    DisplayMode::Daily => 0.0,
                    DisplayMode::Monthly => {
                        f64::from(self.completed_workdays_before(today, calendar)) * daily_pay
                    }
                };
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
            if self.circuit_breaker_enabled
                && elapsed >= total_work_secs.saturating_add(grace_secs)
            {
                return None;
            }
            active_shift = Some((today, elapsed));
        }

        // 3. 计算有效班次内的薪资与状态
        let (shift_date, elapsed) = active_shift?;
        let paid_days = self.effective_paid_days(shift_date.year(), shift_date.month(), calendar);
        let daily_pay = self.monthly_pay / paid_days;
        let base_per_second = daily_pay / f64::from(work_secs);
        let step = if self.unit == SalaryUnit::Minute { 60 } else { 1 };
        let worked = elapsed.min(total_work_secs);

        let regular_worked = worked.min(work_secs);
        let ot_worked = worked.saturating_sub(work_secs);

        let regular_amount = if regular_worked == work_secs {
            daily_pay
        } else {
            base_per_second * f64::from(regular_worked / step * step)
        };

        let ot_amount = match self.overtime_pay_mode {
            OvertimePayMode::BaseSalary => 0.0,
            OvertimePayMode::Multiplier => {
                base_per_second * self.overtime_multiplier * f64::from(ot_worked / step * step)
            }
        };

        let shift_amount = regular_amount + ot_amount;
        let total_amount = match self.display_mode {
            DisplayMode::Daily => shift_amount,
            DisplayMode::Monthly => {
                let prior = self.completed_workdays_before(shift_date, calendar);
                f64::from(prior) * daily_pay + shift_amount
            }
        };

        let (status, rate) = if worked >= total_work_secs {
            let text = if overtime_secs > 0 {
                "加班已结束".into()
            } else {
                "已到下班时间".into()
            };
            (text, None)
        } else if worked >= work_secs {
            let remain = format_clock(total_work_secs - worked);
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
            let remain = format_clock(work_secs - worked);
            let text = if overtime_secs > 0 {
                format!("距加班 {remain}（总剩 {}）", format_clock(total_work_secs - worked))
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

        let progress = (worked as f32 / total_work_secs as f32).clamp(0.0, 1.0);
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
    config: SalaryConfig,
    calendar: ParsedCalendar,
    last_bucket: Option<(NaiveDate, u32)>,
    force_refresh: bool,
    config_revision: u64,
}

impl SalaryPlugin {
    fn cards_at(&self, now: NaiveDateTime) -> Option<lumi_sdk::slots::SlotUpdate> {
        self.config
            .build_metric(now, &self.calendar, self.config_revision)
            .map(|metric| card("summary", "salary", SlotContent::Metric(metric)))
    }
}

impl DataPlugin for SalaryPlugin {
    fn configure(&mut self, config: PluginConfig) -> io::Result<()> {
        let revision = config.revision;
        let (parsed_config, parsed_calendar) = SalaryConfig::from_payload(config)?;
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
        let bucket_tick = if self.config.unit == SalaryUnit::Minute {
            second / 60
        } else {
            second
        };
        let bucket = (now.date(), bucket_tick);
        if !self.force_refresh && self.last_bucket == Some(bucket) {
            return Ok(());
        }
        self.last_bucket = Some(bucket);
        self.force_refresh = false;
        slots.replace(self.cards_at(now))
    }

    fn action(&mut self, action: SlotAction) -> io::Result<()> {
        if action.action != "refresh" || action.address.slot_id != "summary" {
            return Err(invalid("unknown salary action"));
        }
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
            Err(invalid("salary plugin executable and manifest versions differ"))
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
        assert_eq!(manifest.slots.len(), 1);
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
        assert!(config.build_metric(dt(2026, 12, 10, 8, 59, 59), &cal, 1).is_none());
        // 上班中正常显示
        let working = config.build_metric(dt(2026, 12, 10, 13, 0, 0), &cal, 1).unwrap();
        assert_eq!(working.title, "今日收入");
        let monthly = SalaryConfig {
            display_mode: DisplayMode::Monthly,
            ..config.clone()
        };
        let summary = monthly.build_metric(dt(2026, 12, 10, 13, 0, 0), &cal, 1).unwrap();
        assert_eq!(summary.title, "本月收入");
        assert!(summary.value > working.value);
        assert_eq!(summary.progress, working.progress);
        assert_eq!(working.value, 500.0);
        assert!(working.rate.is_some());
        // 下班后 59 分 59 秒仍显示最终金额但停止跳动
        let grace = config.build_metric(dt(2026, 12, 10, 17, 59, 59), &cal, 1).unwrap();
        assert_eq!(grace.value, 1000.0);
        assert!(grace.rate.is_none());
        assert_eq!(grace.detail, "已到下班时间");
        // 下班后满 1 小时（18:00:00）立即熔断隐藏
        assert!(config.build_metric(dt(2026, 12, 10, 18, 0, 0), &cal, 1).is_none());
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
        let ot_mult = config.build_metric(dt(2026, 12, 10, 18, 0, 0), &cal, 1).unwrap();
        assert!((ot_mult.value - 950.0).abs() < 1e-6);
        assert!(ot_mult.detail.contains("1.5x"));
        assert!(ot_mult.rate.is_some());
        // 熔断顺延至 20:00（19:00 + 1h）
        assert!(config.build_metric(dt(2026, 12, 10, 19, 30, 0), &cal, 1).is_some());
        assert!(config.build_metric(dt(2026, 12, 10, 20, 0, 0), &cal, 1).is_none());

        // 切换为原固定工资结算：金额保持 800 且停止跳动，但仍显示加班倒计时
        config.overtime_pay_mode = OvertimePayMode::BaseSalary;
        let ot_base = config.build_metric(dt(2026, 12, 10, 18, 0, 0), &cal, 1).unwrap();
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
        };

        // 2026年12月共23个周一~周五；减去 12-25 自定义休假，加上 12-12 周六补班 => 仍为 23 天
        assert_eq!(config.effective_paid_days(2026, 12, &cal), 23.0);

        // 12-12 虽然是周六，但在 workday_overrides 中，按工作日正常计薪
        let makeup = config.build_metric(dt(2026, 12, 12, 13, 0, 0), &cal, 1).unwrap();
        assert!((makeup.value - 500.0).abs() < 1e-6);
        assert!(makeup.rate.is_some());

        // 12-13 周日：显示放假充电中，不计算
        let sunday = config.build_metric(dt(2026, 12, 13, 13, 0, 0), &cal, 1).unwrap();
        assert_eq!(sunday.value, 0.0);
        assert_eq!(sunday.detail, "放假充电中");
        assert!(sunday.rate.is_none());

        // 12-25 自定义休假：即使在上班时间也不计算
        let custom_holiday = config.build_metric(dt(2026, 12, 25, 10, 0, 0), &cal, 1).unwrap();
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
        let mid_shift = config.build_metric(dt(2026, 12, 12, 2, 0, 0), &cal, 1).unwrap();
        assert!((mid_shift.value - 300.0).abs() < 1e-6);
        assert!(mid_shift.rate.is_some());

        // 周六 07:00（夜班下班满 1 小时熔断后）切换为周六休假态
        let after_grace = config.build_metric(dt(2026, 12, 12, 7, 0, 0), &cal, 1).unwrap();
        assert_eq!(after_grace.detail, "放假充电中");
        assert!(after_grace.rate.is_none());
    }
}