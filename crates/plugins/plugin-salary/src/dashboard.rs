//! 收入页只通过 SDK 已有插槽发布。隐私模式在数据源撤下金额，宿主不留可翻看的数值卡。
use super::*;
use lumi_sdk::{slots::SlotUpdate, storage};

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    private: bool,
    shift: i32,
    accumulated: u32,
    started: Option<u32>,
}

#[derive(Default)]
pub(super) struct Board {
    record: Record,
    daily: SalaryConfig,
    previous_months: Option<(i32, u32, f64)>,
}

fn payday(date: NaiveDate, day: u32) -> NaiveDate {
    let this = date
        .with_day(day.min(days_in_month(date.year(), date.month())))
        .unwrap_or(date);
    if this >= date {
        return this;
    }
    let next = date
        .with_day(1)
        .and_then(|d| d.checked_add_months(chrono::Months::new(1)))
        .unwrap_or(date);
    next.with_day(day.min(days_in_month(next.year(), next.month())))
        .unwrap_or(next)
}

fn list(slot: &str, title: &str, items: Vec<String>) -> SlotUpdate {
    card(
        slot,
        slot,
        SlotContent::List {
            title: title.into(),
            items,
        },
    )
}

// 以正常计薪秒数为时间轴。离线、跨午夜和午休期间无需后台定时写盘。
fn paid_clock(
    cfg: &SalaryConfig,
    cal: &ParsedCalendar,
    now: NaiveDateTime,
) -> (NaiveDate, u32, bool) {
    let date = cfg.shift_date(now, cal);
    let elapsed = (now.date() - date).num_days() * 86400
        + i64::from(now.num_seconds_from_midnight())
        - i64::from(cfg.start_minute) * 60;
    if elapsed < 0 || cfg.is_holiday(date, cal) {
        return (date, 0, false);
    }
    let (from, to) = cfg.break_window().unwrap_or_default();
    let span = cfg.work_minutes * 60;
    let raw = (elapsed as u32).min(span);
    (
        date,
        raw - raw.saturating_sub(from).min(to - from),
        raw < span && !(from..to).contains(&raw),
    )
}

// 从当日计薪曲线反算达成时间，重启后也能还原，无需把薪资历史写入磁盘。
fn milestone_clock(cfg: &SalaryConfig, daily: f64, paid: u32, target: f64, ot: u32) -> (u32, u32) {
    let step = if cfg.unit == SalaryUnit::Minute {
        60
    } else {
        1
    };
    let round_up = |seconds: f64| (seconds.ceil() as u32).div_ceil(step) * step;
    let elapsed = if target <= daily {
        let seconds = round_up(target / daily * f64::from(paid)).min(paid);
        let (from, to) = cfg.break_window().unwrap_or_default();
        seconds + if seconds > from { to - from } else { 0 }
    } else {
        let overtime =
            round_up((target - daily) / daily * f64::from(paid) / cfg.overtime_multiplier);
        cfg.work_minutes * 60 + overtime.min(ot)
    };
    let minute = (cfg.start_minute + elapsed / 60) % 1440;
    (minute / 60, minute % 60)
}

impl Record {
    fn align(&mut self, date: NaiveDate) {
        if self.shift != date.num_days_from_ce() {
            *self = Self {
                private: self.private,
                shift: date.num_days_from_ce(),
                ..Default::default()
            };
        }
    }
    fn total(&self, clock: u32) -> u32 {
        self.accumulated
            .saturating_add(self.started.map_or(0, |start| clock.saturating_sub(start)))
            .min(clock)
    }
    fn toggle(&mut self, clock: u32, allowed: bool) -> io::Result<()> {
        if self.started.is_some() {
            self.accumulated = self.total(clock);
            self.started = None;
        } else if allowed {
            self.started = Some(clock);
        } else {
            return Err(invalid("请在正常计薪时段开始带薪休息"));
        }
        Ok(())
    }
}

impl Board {
    pub(super) fn load(cfg: &SalaryConfig) -> io::Result<Self> {
        let file = storage::data_dir()?.join("salary-state.json");
        let record = match std::fs::read(file) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Record::default(),
            Err(e) => return Err(e),
        };
        Ok(Self::new(cfg, record))
    }

    fn new(cfg: &SalaryConfig, record: Record) -> Self {
        let mut daily = cfg.clone();
        daily.display_mode = DisplayMode::Daily;
        daily.circuit_breaker_enabled = false;
        Self {
            record,
            daily,
            previous_months: None,
        }
    }

    // 隐私模式下没有金额需要逐秒推送，仍需按分钟更新上下班和午休状态。
    pub(super) fn minute_updates(&self) -> bool {
        !self.running() && (self.record.private || self.daily.unit == SalaryUnit::Minute)
    }

    fn running(&self) -> bool {
        self.record.started.is_some()
    }

    pub(super) fn act(
        &mut self,
        action: &SlotAction,
        now: NaiveDateTime,
        cfg: &SalaryConfig,
        cal: &ParsedCalendar,
    ) -> io::Result<()> {
        if !cfg.is_active() {
            return Err(invalid("请先启用实时工资"));
        }
        let mut next = self.record.clone();
        match (
            action.address.slot_id.as_str(),
            action.address.item_id.as_str(),
            action.action.as_str(),
        ) {
            ("summary", "salary", "refresh") => return Ok(()),
            ("privacy", "privacy", "privacy") => next.private = !next.private,
            ("rest", "rest", "rest") => {
                let (day, clock, allowed) = paid_clock(cfg, cal, now);
                next.align(day);
                next.toggle(clock, allowed)?;
            }
            _ => return Err(invalid("未知的工资操作")),
        }
        storage::atomic_write(
            &storage::data_dir()?.join("salary-state.json"),
            &serde_json::to_vec(&next)?,
        )?;
        self.record = next;
        Ok(())
    }

    // 每月首次计算一次，工资、排班或补班变更时由 configure 丢弃缓存。
    fn year_base(&mut self, date: NaiveDate, cal: &ParsedCalendar, paid: u32) -> f64 {
        let (year, month) = (date.year(), date.month());
        if let Some((y, m, value)) = self.previous_months
            && (y, m) == (year, month)
        {
            return value;
        }
        let cfg = &self.daily;
        let mut value = 0.0;
        for m in 1..month {
            if let Some(first) = NaiveDate::from_ymd_opt(year, m, 1) {
                let mask = cfg.workday_mask(year, m, cal);
                let daily = cfg.monthly_pay / cfg.effective_paid_days(year, m, cal);
                value += cfg.mask_income(first, cal, mask, daily, paid);
            }
        }
        self.previous_months = Some((year, month, value));
        value
    }

    pub(super) fn cards(
        &mut self,
        now: NaiveDateTime,
        cfg: &SalaryConfig,
        cal: &ParsedCalendar,
        rev: u64,
    ) -> Vec<SlotUpdate> {
        if !cfg.is_active() {
            return Vec::new();
        }
        let (date, clock, allowed) = paid_clock(cfg, cal, now);
        self.record.align(date);
        let (from, to) = cfg.break_window().unwrap_or_default();
        let paid = cfg.work_minutes * 60 - (to - from);
        let due = payday(now.date(), cfg.payday);
        let days = (due - now.date()).num_days();
        let private = self.record.private;
        let mut cards = vec![list(
            "privacy",
            if private {
                "点击显示收入"
            } else {
                "点击隐藏收入"
            },
            vec![
                if days == 0 {
                    "今天发薪".into()
                } else {
                    format!("距发薪 {days} 天")
                },
                due.format("%Y 年 %m 月 %d 日").to_string(),
                if private {
                    "隐私模式已开启".into()
                } else {
                    "按当前排班估算".into()
                },
            ],
        )];
        let rest = self.record.total(clock);
        let daily = cfg.monthly_pay / cfg.effective_paid_days(date.year(), date.month(), cal);
        if self.running() && clock >= paid {
            self.record.accumulated = rest;
            self.record.started = None;
        }
        let rest_title = if self.running() {
            "点击结束摸鱼"
        } else if allowed {
            "点击开始摸鱼"
        } else {
            "带薪休息"
        };
        let mut lines = vec![format!(
            "本班次 {:02}:{:02}:{:02}",
            rest / 3600,
            rest / 60 % 60,
            rest % 60
        )];
        if !private {
            lines.push(format!(
                "已含在工资中 ¥{:.2}",
                daily * f64::from(rest) / f64::from(paid)
            ));
        }
        lines.push(
            if clock >= paid {
                "本班次已结束"
            } else if !allowed && self.running() {
                "午休暂停 · 复工后继续"
            } else if !allowed {
                "仅正常工时计时"
            } else if self.running() {
                "计时中 · 午休自动暂停"
            } else {
                "点击卡片开始计时"
            }
            .into(),
        );
        let rest_slot = if allowed || self.running() {
            "rest"
        } else {
            "rest_idle"
        };
        cards.push(list(rest_slot, rest_title, lines));
        if private {
            return cards;
        }
        if let Some(metric) = cfg.build_metric(now, cal, rev) {
            cards.push(card("summary", "salary", SlotContent::Metric(metric)));
        }
        let Some(today) = self.daily.build_metric(now, cal, rev) else {
            return cards;
        };
        let month = cfg.completed_income(date, cal, daily, paid) + today.value;
        let year = self.year_base(date, cal, paid) + month;
        let ot = cfg.overtime_on(date, cal);
        let daily_detail = if ot > 0 && today.progress.is_some() {
            format!("{} · 加班 {} 分", date.format("%m-%d"), ot / 60)
        } else {
            date.format("%m-%d 班次").to_string()
        };
        for (id, title, value, detail, progress) in [
            (
                "a_day",
                "今日收入",
                today.value,
                today.detail.clone(),
                today.progress,
            ),
            (
                "b_month",
                "本月累计",
                month,
                format!("{} 月 · 排班估算", date.month()),
                None,
            ),
            (
                "c_year",
                "本年累计",
                year,
                format!("{} 年 · 排班估算", date.year()),
                None,
            ),
        ] {
            cards.push(card(
                "income",
                id,
                SlotContent::Metric(MetricContent {
                    title: title.into(),
                    detail,
                    value,
                    unit: "元".into(),
                    rate: None,
                    progress,
                    show_compact: false,
                    revision: rev,
                }),
            ));
        }
        let mut goals = vec![daily_detail];
        for (name, target) in [
            ("第一杯咖啡", 15.0),
            ("第一顿午餐", 30.0),
            ("小火锅", 100.0),
        ] {
            goals.push(if today.value >= target {
                let (hour, minute) = milestone_clock(cfg, daily, paid, target, ot);
                format!("{hour:02}:{minute:02} · {name} ✓")
            } else {
                format!("{name} 还差 ¥{:.2}", target - today.value)
            });
        }
        cards.push(list("goals", "今日里程碑", goals));
        cards
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_sdk::{Manifest, slots::SlotAddress};
    use serde_json::json;
    fn date(text: &str) -> NaiveDate {
        NaiveDate::parse_from_str(text, "%Y-%m-%d").unwrap()
    }
    fn parse(values: Value) -> io::Result<(SalaryConfig, ParsedCalendar)> {
        let manifest: Manifest = serde_json::from_str(include_str!("../manifest.json"))?;
        let values = manifest.config_values(values.as_object().unwrap().clone())?;
        SalaryConfig::from_payload(PluginConfig {
            schema_version: 1,
            revision: 1,
            values,
        })
    }
    #[test]
    fn goals_skip_lunch_and_use_overtime_multiplier() {
        let cfg = SalaryConfig {
            break_enabled: true,
            work_minutes: 540,
            ..Default::default()
        };
        assert_eq!(milestone_clock(&cfg, 80.0, 28800, 30.0, 3600), (12, 0));
        assert_eq!(milestone_clock(&cfg, 80.0, 28800, 40.0, 3600), (14, 0));
        assert_eq!(milestone_clock(&cfg, 80.0, 28800, 95.0, 3600), (19, 0));
    }

    #[test]
    fn payday_rolls_over_and_clamps_for_leap_years() {
        for (now, day, due) in [
            ("2028-02-01", 31, "2028-02-29"),
            ("2027-02-28", 31, "2027-02-28"),
            ("2026-12-31", 15, "2027-01-15"),
        ] {
            assert_eq!(payday(date(now), day), date(due));
        }
    }

    #[test]
    fn saturday_rotation_survives_new_year_and_respects_overrides() {
        let (mut cfg,cal)=parse(json!({"weekend_mode":"alternate","working_saturday":"2026-12-26","workday_overrides":"2027-01-03","holiday_dates":"2027-01-09"})).unwrap();
        for (day, holiday) in [
            ("2026-12-19", true),
            ("2026-12-26", false),
            ("2027-01-02", true),
            ("2027-01-03", false),
            ("2027-01-09", true),
            ("2027-01-23", false),
        ] {
            assert_eq!(cfg.is_holiday(date(day), &cal), holiday);
        }
        cfg.weekend_mode = WeekendMode::Single;
        assert!(!cfg.is_holiday(date("2027-01-02"), &cal));
        assert!(cfg.is_holiday(date("2027-01-10"), &cal));
        assert!(
            parse(json!({"weekend_mode":"alternate","working_saturday":"2026-12-27"})).is_err()
        );
    }

    #[test]
    fn income_cards_use_real_manifest_and_override_default_overtime() {
        let (cfg,cal)=parse(json!({"enabled":true,"monthly_pay":16000,"monthly_auto_paid_days":false,"paid_days":20,"overtime_hours":1,"overtime_dates":"2026-02-02=2，2026-02-03=0","display_mode":"monthly"})).unwrap();
        let mut board = Board::new(&cfg, Record::default());
        let cards = board.cards(
            date("2026-02-03").and_hms_opt(17, 0, 0).unwrap(),
            &cfg,
            &cal,
            1,
        );
        let manifest: Manifest = serde_json::from_str(include_str!("../manifest.json")).unwrap();
        for card in &cards {
            let spec = manifest
                .slots
                .iter()
                .find(|s| s.id == card.address.slot_id)
                .unwrap();
            assert!(card.address.valid());
            card.content.validate(&spec.template).unwrap();
            if spec.id != "summary" {
                assert_eq!(spec.tab_title.as_deref(), Some("收入"));
            }
        }
        let value = |id: &str| match &cards
            .iter()
            .find(|c| c.address.item_id == id)
            .unwrap()
            .content
        {
            SlotContent::Metric(m) => m.value,
            _ => panic!(),
        };
        assert_eq!(value("a_day"), 800.0);
        assert_eq!(value("b_month"), 1900.0);
        assert_eq!(value("salary"), 1900.0);
        assert_eq!(value("c_year"), 21.0 * 950.0 + 1900.0);
        assert!(parse(json!({"overtime_dates":"2026-02-01=2,2026-02-01=1"})).is_err());
        assert!(parse(json!({"overtime_dates":"2026-02-29=2"})).is_err());
        assert!(parse(json!({"work_minutes":1380,"overtime_dates":"2026-02-02=2"})).is_err());
    }

    #[test]
    fn private_and_rest_actions_survive_restart_without_leaking_amounts() {
        let dir = std::env::temp_dir().join(format!(
            "lumi-salary-test-{}-{}",
            std::process::id(),
            Local::now().timestamp_micros()
        ));
        storage::initialize(dir.clone()).unwrap();
        let (cfg,cal)=parse(json!({"enabled":true,"monthly_pay":16000,"show_compact":true,"break_enabled":true,"work_minutes":540})).unwrap();
        let at = |h, m| date("2026-12-21").and_hms_opt(h, m, 0).unwrap();
        let action = |name: &str| SlotAction {
            action: name.into(),
            address: SlotAddress {
                slot_id: name.into(),
                item_id: name.into(),
            },
        };
        let mut board = Board::load(&cfg).unwrap();
        assert!(board.act(&action("rest"), at(8, 59), &cfg, &cal).is_err());
        board.act(&action("rest"), at(11, 45), &cfg, &cal).unwrap();
        board
            .act(&action("privacy"), at(12, 0), &cfg, &cal)
            .unwrap();
        let mut board = Board::load(&cfg).unwrap();
        let cards = board.cards(at(13, 15), &cfg, &cal, 1);
        assert_eq!(cards.len(), 2);
        assert!(
            cards
                .iter()
                .all(|c| matches!(c.content, SlotContent::List { .. }))
        );
        assert!(!serde_json::to_string(&cards).unwrap().contains('¥'));
        assert!(
            cards
                .iter()
                .any(|c| c.content.detail().contains("00:30:00"))
        );
        board.act(&action("rest"), at(13, 15), &cfg, &cal).unwrap();
        board
            .act(&action("privacy"), at(13, 15), &cfg, &cal)
            .unwrap();
        let mut board = Board::load(&cfg).unwrap();
        let cards = board.cards(at(14, 0), &cfg, &cal, 1);
        assert!(cards.iter().any(|c| c.address.slot_id == "summary"));
        assert!(
            cards
                .iter()
                .any(|c| c.content.detail().contains("00:30:00"))
        );
        board.act(&action("rest"), at(17, 55), &cfg, &cal).unwrap();
        let cards = board.cards(at(22, 0), &cfg, &cal, 1);
        assert!(
            cards
                .iter()
                .any(|c| c.content.detail().contains("00:35:00"))
        );
        let cards = board.cards(
            date("2026-12-22").and_hms_opt(10, 0, 0).unwrap(),
            &cfg,
            &cal,
            1,
        );
        assert!(
            cards
                .iter()
                .any(|c| c.content.detail().contains("00:00:00"))
        );
        std::fs::remove_file(dir.join("salary-state.json")).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
