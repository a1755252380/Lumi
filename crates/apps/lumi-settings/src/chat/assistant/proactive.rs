//! P17 低打扰本机主动建议门控。
//! 不常驻轮询、不调用模型、不启动插件；只在用户已打开轻语且状态明确正常时评估。
use super::Vault;
use chrono::{Datelike, Days, NaiveDate, Timelike};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EnvState {
    Normal,
    Fullscreen,
    QuietTime,
    ActiveFocus,
    Unknown,
}

/// 采样当前桌面打扰状态。仅在明确允许通知、非专注且非静默时段时返回 `Normal`。
#[cfg(windows)]
pub(super) fn detect_environment(focus_enabled: bool) -> EnvState {
    use windows::Win32::UI::Shell::{
        QUNS_ACCEPTS_NOTIFICATIONS, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_QUIET_TIME,
        QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
    };

    if focus_enabled {
        return EnvState::ActiveFocus;
    }
    let hour = chrono::Local::now().hour();
    if !(8..22).contains(&hour) {
        return EnvState::QuietTime;
    }
    // SAFETY: SHQueryUserNotificationState 仅读取当前用户会话的通知状态枚举。
    match unsafe { SHQueryUserNotificationState() } {
        Ok(QUNS_ACCEPTS_NOTIFICATIONS) => EnvState::Normal,
        Ok(QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE | QUNS_BUSY) => {
            EnvState::Fullscreen
        }
        Ok(QUNS_QUIET_TIME) => EnvState::QuietTime,
        _ => EnvState::Unknown,
    }
}

#[cfg(not(windows))]
pub(super) fn detect_environment(focus_enabled: bool) -> EnvState {
    if focus_enabled {
        return EnvState::ActiveFocus;
    }
    let hour = chrono::Local::now().hour();
    if !(8..22).contains(&hour) {
        return EnvState::QuietTime;
    }
    EnvState::Unknown
}

/// 仅记录非临时聊天、已开启学习且时长在 1..=240 分钟内的成功专注。
pub(super) fn record_focus_sample(v: &mut Vault, minutes: u16, temporary: bool) {
    if temporary || !v.assistant_learn || !(1..=240).contains(&minutes) {
        return;
    }
    let count = v
        .assistant_recent
        .filter(|(old, _)| *old == minutes)
        .map_or(1, |(_, c)| c.saturating_add(1));
    v.assistant_recent = Some((minutes, count));
}

/// 计算当前是否应该在轻语中展示一条本机默认时长建议。
pub(super) fn pending_tip_minutes(
    v: &Vault,
    temporary: bool,
    env: EnvState,
    today: NaiveDate,
) -> Option<u16> {
    if temporary || env != EnvState::Normal || !v.assistant_learn || !v.assistant_suggest {
        return None;
    }
    let (minutes, count) = v.assistant_recent?;
    if count < 3 || v.assistant_focus == Some(minutes) {
        return None;
    }
    if let Some(next_day) = v.assistant_suggest_next_day.as_deref() {
        let allowed = NaiveDate::parse_from_str(next_day, "%Y-%m-%d").ok()?;
        if today < allowed {
            return None;
        }
    }
    Some(minutes)
}

/// 展示一次后写入次日日期，保证每日最多提示一次。
pub(super) fn mark_tip_shown(v: &mut Vault, today: NaiveDate) {
    if let Some(next) = today.checked_add_days(Days::new(1)) {
        v.assistant_suggest_next_day = Some(next.format("%Y-%m-%d").to_string());
    }
}

/// 拒绝同类建议后冷却七天。
pub(super) fn mark_tip_rejected(v: &mut Vault, today: NaiveDate) {
    if let Some(next) = today.checked_add_days(Days::new(7)) {
        v.assistant_suggest_next_day = Some(next.format("%Y-%m-%d").to_string());
    }
}

pub(super) fn format_basis(v: &Vault) -> String {
    let default_text = match v.assistant_focus {
        Some(m) => format!("默认时长 {m} 分钟"),
        None => "默认时长 未设置".to_string(),
    };
    let sample_text = match v.assistant_recent {
        Some((m, c)) => format!("连续选择 {m} 分钟 {c} 次"),
        None => "尚无学习记录".to_string(),
    };
    let cooldown = v
        .assistant_suggest_next_day
        .as_deref()
        .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
        .map(|d| format!(" · 下次可建议 {}-{:02}-{:02}", d.year(), d.month(), d.day()))
        .unwrap_or_default();
    format!("{default_text} · {sample_text}{cooldown}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 30).unwrap()
    }

    #[test]
    fn defaults_and_independent_toggles() {
        let mut v = Vault::empty("persona-a");
        assert!(!v.assistant_learn);
        assert!(!v.assistant_suggest);
        assert_eq!(pending_tip_minutes(&v, false, EnvState::Normal, today()), None);

        v.assistant_learn = true;
        for _ in 0..3 {
            record_focus_sample(&mut v, 45, false);
        }
        // 学习开启但主动建议关闭时，不主动提示。
        assert_eq!(pending_tip_minutes(&v, false, EnvState::Normal, today()), None);

        v.assistant_suggest = true;
        assert_eq!(
            pending_tip_minutes(&v, false, EnvState::Normal, today()),
            Some(45)
        );
        // 已有相同默认值时不再建议。
        v.assistant_focus = Some(45);
        assert_eq!(pending_tip_minutes(&v, false, EnvState::Normal, today()), None);
    }

    #[test]
    fn gates_block_temporary_and_non_normal_environments() {
        let mut v = Vault::empty("persona-a");
        v.assistant_learn = true;
        v.assistant_suggest = true;
        // 临时聊天不累计学习样本。
        for _ in 0..3 {
            record_focus_sample(&mut v, 45, true);
        }
        assert!(v.assistant_recent.is_none());

        for _ in 0..3 {
            record_focus_sample(&mut v, 45, false);
        }
        assert_eq!(pending_tip_minutes(&v, true, EnvState::Normal, today()), None);
        for env in [
            EnvState::Fullscreen,
            EnvState::QuietTime,
            EnvState::ActiveFocus,
            EnvState::Unknown,
        ] {
            assert_eq!(pending_tip_minutes(&v, false, env, today()), None);
        }
    }

    #[test]
    fn daily_cap_and_seven_day_reject_cooldown() {
        let mut v = Vault::empty("persona-a");
        v.assistant_learn = true;
        v.assistant_suggest = true;
        for _ in 0..3 {
            record_focus_sample(&mut v, 45, false);
        }
        mark_tip_shown(&mut v, today());
        assert_eq!(pending_tip_minutes(&v, false, EnvState::Normal, today()), None);
        let tomorrow = today().checked_add_days(Days::new(1)).unwrap();
        assert_eq!(
            pending_tip_minutes(&v, false, EnvState::Normal, tomorrow),
            Some(45)
        );

        mark_tip_rejected(&mut v, tomorrow);
        let day6 = tomorrow.checked_add_days(Days::new(6)).unwrap();
        let day7 = tomorrow.checked_add_days(Days::new(7)).unwrap();
        assert_eq!(pending_tip_minutes(&v, false, EnvState::Normal, day6), None);
        assert_eq!(
            pending_tip_minutes(&v, false, EnvState::Normal, day7),
            Some(45)
        );
    }

    #[test]
    fn disable_learning_preserves_manual_default() {
        let mut v = Vault::empty("persona-a");
        v.assistant_learn = true;
        v.assistant_suggest = true;
        v.assistant_focus = Some(30);
        for _ in 0..3 {
            record_focus_sample(&mut v, 45, false);
        }
        super::super::preference(&mut v, "关闭习惯建议").unwrap();
        assert!(!v.assistant_learn);
        assert!(v.assistant_recent.is_none());
        assert_eq!(v.assistant_focus, Some(30));
        assert!(v.assistant_suggest);
        super::super::preference(&mut v, "清除专注偏好").unwrap();
        assert_eq!(v.assistant_focus, None);
    }
}
