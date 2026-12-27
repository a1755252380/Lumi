//! 日常工具页（倒数日与待办事项）的数据转换与校验。

use chrono::{Datelike, Duration, Local, NaiveDate};
use lumi_core::config::AppConfig;
use lumi_render::widgets::days_until;
use slint::{ComponentHandle, ModelRc, VecModel};

use crate::{DailyCountdownRow, DailyTodoRow, Settings, SettingsCenter};

pub(crate) const MAX_COUNTDOWN_TITLE_CHARS: usize = 40;
pub(crate) const MAX_TODO_CHARS: usize = 100;
pub(crate) const MAX_TODOS: usize = 100;

/// 严格校验 `YYYY-MM-DD` 目标日期。
pub(crate) fn validate_date(raw: &str) -> bool {
    days_until(raw.trim()).is_some()
}

/// 解析 `YYYY-MM-DD` 为 `(year, month, day)`；无效时返回 `(0, 0, 0)`。
pub(crate) fn parse_ymd(raw: &str) -> (i32, i32, i32) {
    match NaiveDate::parse_from_str(raw.trim(), "%Y-%m-%d") {
        Ok(d) => (d.year(), d.month() as i32, d.day() as i32),
        Err(_) => (0, 0, 0),
    }
}

/// 生成快捷目标日期：`+7天`、`+30天`、`年底`，返回 `(year, month, day, text)`。
pub(crate) fn quick_date_parts(key: &str) -> (i32, i32, i32, String) {
    let today = Local::now().date_naive();
    let target = match key {
        "7" => today + Duration::days(7),
        "30" => today + Duration::days(30),
        "year-end" => NaiveDate::from_ymd_opt(today.year(), 12, 31).unwrap_or(today),
        _ => today,
    };
    (
        target.year(),
        target.month() as i32,
        target.day() as i32,
        target.format("%Y-%m-%d").to_string(),
    )
}

/// 生成快捷目标日期：`+7天`、`+30天`、`年底`。
#[allow(dead_code)]
pub(crate) fn quick_date(key: &str) -> String {
    quick_date_parts(key).3
}

/// 返回倒数日徽章文案与语义样式：0=默认(剩余)、1=今天(成功色)、2=已过或未设日期(弱化色)。
pub(crate) fn format_countdown_badge(target_date: &str) -> (String, i32) {
    match days_until(target_date.trim()) {
        Some(0) => ("今天".into(), 1),
        Some(d) if d > 0 => (format!("还有 {d} 天"), 0),
        Some(d) => (format!("已过 {} 天", d.unsigned_abs()), 2),
        None => ("未设日期".into(), 2),
    }
}

/// 将 `AppConfig` 中的倒数日、待办与剪贴板状态同步至 Slint 全局 `Settings`。
pub(crate) fn sync(ui: &SettingsCenter, config: &AppConfig) {
    let settings = ui.global::<Settings>();
    let widgets = &config.widgets;

    let today = Local::now().date_naive();
    settings.set_daily_today_year(today.year());
    settings.set_daily_today_month(today.month() as i32);
    settings.set_daily_today_day(today.day() as i32);

    let items = widgets.normalized_countdown_items();
    let active_idx = if items.is_empty() {
        0
    } else {
        widgets.countdown_active_index.min(items.len() - 1)
    };
    let countdown_rows: Vec<DailyCountdownRow> = items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let (badge, badge_kind) = format_countdown_badge(&item.target_date);
            let (target_year, target_month, target_day) = parse_ymd(&item.target_date);
            DailyCountdownRow {
                title: item.title.as_str().into(),
                target_date: item.target_date.as_str().into(),
                target_year,
                target_month,
                target_day,
                badge: badge.into(),
                badge_kind,
                active: i == active_idx,
            }
        })
        .collect();
    settings.set_daily_countdown_count(items.len() as i32);
    settings.set_daily_countdown_enabled(widgets.countdown_enabled);
    settings.set_daily_countdowns(ModelRc::new(VecModel::from(countdown_rows)));

    let filter = settings.get_daily_todo_filter();
    let total = widgets.todos.len();
    let done_count = widgets.todos.iter().filter(|t| t.done).count();
    let left_count = total - done_count;
    let todo_rows: Vec<DailyTodoRow> = widgets
        .todos
        .iter()
        .enumerate()
        .filter(|(_, t)| match filter {
            1 => !t.done,
            2 => t.done,
            _ => true,
        })
        .map(|(i, t)| DailyTodoRow {
            index: i as i32,
            text: t.text.as_str().into(),
            done: t.done,
        })
        .collect();
    settings.set_daily_todo_count(format!("{left_count}/{total}").into());
    settings.set_daily_todo_done_count(done_count as i32);
    settings.set_daily_todo_enabled(widgets.todo_enabled);
    settings.set_daily_todo_hide_done(widgets.cards[7].hide_done);
    settings.set_daily_todos(ModelRc::new(VecModel::from(todo_rows)));

    settings.set_daily_clipboard_enabled(config.clipboard.enabled);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_date_and_validation() {
        assert!(validate_date(&quick_date("7")));
        assert!(validate_date(&quick_date("30")));
        assert!(validate_date(&quick_date("year-end")));
        let (y, m, d, text) = quick_date_parts("7");
        assert_eq!(parse_ymd(&text), (y, m, d));
        assert_eq!(parse_ymd("2026-02-30"), (0, 0, 0));
        assert_eq!(parse_ymd("not-a-date"), (0, 0, 0));
        assert!(!validate_date("2026-02-30"));
        assert!(!validate_date("not-a-date"));
        let (_, kind) = format_countdown_badge("bad");
        assert_eq!(kind, 2);
    }
}
