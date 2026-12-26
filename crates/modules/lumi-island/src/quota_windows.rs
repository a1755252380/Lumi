use lumi_core::event::{QuotaSnapshot, QuotaStatus};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Period {
    FiveHours,
    Week,
}

pub(crate) fn label(item: &QuotaSnapshot) -> &str {
    item.account_label
        .strip_prefix(&item.source_account)
        .and_then(|rest| rest.strip_prefix(" · "))
        .unwrap_or(&item.account_label)
}

fn key(item: &QuotaSnapshot) -> (&str, Option<Period>) {
    let name = label(item).trim();
    let period = match item.window_seconds {
        Some(18_000) => Some(Period::FiveHours),
        Some(604_800) => Some(Period::Week),
        Some(_) => return (name, None),
        None => None,
    };
    for (cadence, tags) in [
        (Period::FiveHours, &["5 小时", "5小时", "5h"][..]),
        (
            Period::Week,
            &["本周", "每周", "周额度", "7 天", "7天", "weekly", "7d"][..],
        ),
    ] {
        if period.is_some_and(|known| known != cadence) {
            continue;
        }
        for tag in tags {
            if let Some(prefix) = name.strip_suffix(tag)
                && (prefix.is_empty() || prefix.ends_with([' ', '·', '-']))
            {
                return (prefix.trim_end_matches([' ', '·', '-']), Some(cadence));
            }
        }
    }
    (name, period)
}

#[allow(dead_code)]
pub(crate) fn group_label(item: &QuotaSnapshot) -> &str {
    let (pool, period) = key(item);
    if period.is_some() && pool.is_empty() {
        &item.source_account
    } else {
        pool
    }
}

pub(crate) fn balance_source(item: &QuotaSnapshot) -> bool {
    item.balance_details.is_some()
        || matches!(item.provider.trim().to_ascii_lowercase().as_str(), "deepseek" | "kimi" | "moonshot")
}

pub(crate) fn same_group(a: &QuotaSnapshot, b: &QuotaSnapshot) -> bool {
    if a.provider != b.provider || a.source_account != b.source_account {
        return false;
    }
    if balance_source(a) && balance_source(b) {
        return a.unit == b.unit;
    }
    let (a_pool, a_period) = key(a);
    let (b_pool, b_period) = key(b);
    if a_period.is_some() && b_period.is_some() {
        a_pool == b_pool
    } else {
        a_period == b_period && a.account_label == b.account_label
    }
}

/// 同一账户的多个模型百分比窗口合并在一屏展示（最多 4 环），跳过停用/错误或非百分比条目，与设置中心一致。
pub(crate) fn comparison<'a>(
    items: &'a [QuotaSnapshot],
    selected: &QuotaSnapshot,
) -> Vec<&'a QuotaSnapshot> {
    if balance_source(selected) {
        return Vec::new();
    }
    let mut rows: Vec<&QuotaSnapshot> = Vec::new();
    for item in items {
        if item.provider != selected.provider
            || item.source_account != selected.source_account
            || balance_source(item)
            || percent(item, true).is_none()
        {
            continue;
        }
        let dup = rows.iter().any(|other| {
            let (ka, pa) = key(other);
            let (kb, pb) = key(item);
            if pa.is_some() && pb.is_some() {
                ka == kb && pa == pb
            } else {
                other.account_label == item.account_label
            }
        });
        if dup {
            continue;
        }
        rows.push(item);
        if rows.len() == 4 {
            break;
        }
    }
    if rows.len() >= 2 || (rows.len() == 1 && percent(selected, true).is_none()) {
        rows
    } else {
        Vec::new()
    }
}

/// 同一账户中无法画为百分比圆环的附加信息行（如停用提示、积分等），与设置中心卡片 `extras` 对齐。
pub(crate) fn extras<'a>(
    items: &'a [QuotaSnapshot],
    selected: &QuotaSnapshot,
) -> Vec<&'a QuotaSnapshot> {
    if balance_source(selected) {
        return Vec::new();
    }
    items
        .iter()
        .filter(|item| {
            item.provider == selected.provider
                && item.source_account == selected.source_account
                && !balance_source(item)
                && percent(item, true).is_none()
                && (matches!(item.status, QuotaStatus::Error(_))
                    || (!item.unit.is_empty() && item.used.is_finite()))
        })
        .collect()
}

pub(crate) fn windows<'a>(
    items: &'a [QuotaSnapshot],
    selected: &QuotaSnapshot,
) -> [Option<&'a QuotaSnapshot>; 2] {
    [Period::FiveHours, Period::Week].map(|period| {
        items
            .iter()
            .filter(|item| same_group(item, selected) && key(item).1 == Some(period))
            .min_by_key(|item| matches!(item.status, QuotaStatus::Error(_)))
    })
}

pub(crate) fn percent(item: &QuotaSnapshot, remaining: bool) -> Option<f32> {
    if matches!(item.status, QuotaStatus::Error(_))
        || !item.used.is_finite()
        || !item.limit.is_finite()
        || item.limit <= 0.0
    {
        return None;
    }
    let used = (item.used / item.limit).clamp(0.0, 1.0) as f32;
    Some(if remaining { 1.0 - used } else { used })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(name: &str, seconds: Option<i64>) -> QuotaSnapshot {
        QuotaSnapshot {
            provider: "antigravity".into(),
            source_account: "Work".into(),
            account_label: format!("Work · {name}"),
            used: 25.0,
            limit: 100.0,
            unit: "%".into(),
            reset_at: None,
            window_seconds: seconds,
            balance_details: None,
            status: QuotaStatus::Ok,
            accent_rgb: None,
        }
    }

    #[test]
    fn pairs_windows_from_one_pool_even_when_other_windows_are_interleaved() {
        let items = [
            sample("Gemini 5 小时", Some(18_000)),
            sample("Claude/GPT 本周", Some(604_800)),
            sample("Gemini 本周", Some(604_800)),
        ];
        assert_eq!(
            windows(&items, &items[0]),
            [Some(&items[0]), Some(&items[2])]
        );
        assert_eq!(windows(&items, &items[1]), [None, Some(&items[1])]);
        assert_eq!(percent(&items[0], true), Some(0.75));
        assert_eq!(percent(&items[0], false), Some(0.25));
    }

    #[test]
    fn comparison_keeps_accounts_separate_and_caps_at_four() {
        let mut items = vec![
            sample("A 5 小时", Some(18_000)),
            sample("B 本周", Some(604_800)),
            sample("B 5 小时", Some(18_000)),
            sample("A 本周", Some(604_800)),
            sample("C 5 小时", Some(18_000)),
        ];
        // 超出四环时保留前 4 个有效窗口，不丢弃同账户其他模型
        assert_eq!(comparison(&items, &items[0]).len(), 4);
        items[4].source_account = "Other".into();
        assert_eq!(comparison(&items, &items[0]).len(), 4);
        assert!(comparison(&items, &items[4]).is_empty());
        // 某个兄弟窗口停用/报错时跳过该条，保留其余 3 个有效圆环
        items[2].status = QuotaStatus::Error("offline".into());
        assert_eq!(comparison(&items, &items[0]).len(), 3);
        assert_eq!(extras(&items, &items[0]).len(), 1);
    }

    #[test]
    fn comparison_and_extras_match_antigravity_cli_with_disabled_window_and_points() {
        let mut claude_wk = sample("Claude/GPT 本周", Some(604_800));
        claude_wk.used = 100.0;
        let mut gemini_5h = sample("Gemini 5 小时", Some(18_000));
        gemini_5h.used = 66.37;
        let mut gemini_wk = sample("Gemini 本周", Some(604_800));
        gemini_wk.used = 59.91;
        let mut claude_5h = sample("Claude/GPT 5 小时", Some(18_000));
        claude_5h.status = QuotaStatus::Error("额度已停用".into());
        let mut points = sample("积分", None);
        points.used = 0.0;
        points.limit = 0.0;
        points.unit = "积分".into();

        let items = [claude_wk, gemini_5h, gemini_wk, claude_5h, points];
        let rings = comparison(&items, &items[0]);
        assert_eq!(rings.len(), 3);
        assert_eq!(label(rings[0]), "Claude/GPT 本周");
        assert_eq!(label(rings[1]), "Gemini 5 小时");
        assert_eq!(label(rings[2]), "Gemini 本周");

        let extra_rows = extras(&items, &items[0]);
        assert_eq!(extra_rows.len(), 2);
        assert_eq!(label(extra_rows[0]), "Claude/GPT 5 小时");
        assert_eq!(label(extra_rows[1]), "积分");
    }

    #[test]
    fn imports_known_legacy_labels_without_guessing_other_cycles() {
        let items = [
            sample("5 小时", None),
            sample("7 天", None),
            sample("7 天", Some(86_400)),
        ];
        assert_eq!(
            windows(&items, &items[1]),
            [Some(&items[0]), Some(&items[1])]
        );
        assert_eq!(windows(&items, &items[2]), [None, None]);
    }
}
