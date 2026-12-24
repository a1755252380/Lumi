use super::*;
use crate::mailbox::{MailBody, MailDetail};
use lumi_core::event::{MailPreview, OtpAlert};

const FILTERS: [(MailFilter, &str); 3] = [
    (MailFilter::All, "全部邮件"),
    (MailFilter::Verification, "验证码"),
    (MailFilter::Other, "其他"),
];

pub(super) fn inline_preview(state: &IslandState, tier: LayoutTier) -> bool {
    tier == LayoutTier::ExtraLarge && matches!(state.panel_detail, Some(PanelDetail::Mail(_)))
}

// 宿主只维护一个有效验证码。相同主题可能重复投递，无法唯一定位时不显示行内复制。
fn matching_code(state: &IslandState, now: Instant) -> Option<(&str, &OtpAlert)> {
    let alert = state.pending_otp(now)?;
    let snapshot = &state.mailbox.snapshot;
    if alert.subject.is_empty()
        || alert.code.is_empty()
        || snapshot.accounts.get(snapshot.account_index)? != &alert.account_label
    {
        return None;
    }
    let mut matches = snapshot
        .entries
        .iter()
        .filter(|entry| entry.subject == alert.subject && entry.sender == alert.sender);
    let key = matches.next()?.key.as_str();
    matches.next().is_none().then_some((key, alert))
}

fn masked_account(name: &str) -> String {
    let Some((user, domain)) = name.rsplit_once('@') else {
        return name.to_owned();
    };
    let prefix: String = user
        .chars()
        .take(3.min(user.chars().count().saturating_sub(1)))
        .collect();
    format!("{prefix}***@{domain}")
}

pub(super) struct MailLayout {
    top_bar: D2D_RECT_F,
    seg_rects: [D2D_RECT_F; 3],
    list: D2D_RECT_F,
    preview: Option<D2D_RECT_F>,
}

impl MailLayout {
    pub(super) fn new(area: D2D_RECT_F, tier: LayoutTier) -> Self {
        let top_bar = rect(
            area.left,
            area.top,
            area.right,
            area.top + primitives::SegmentedControl::HEIGHT,
        );
        let seg = primitives::SegmentedControl::new(area.left, area.top, &["全部邮件", "验证码", "其他"]);
        let seg_rects = [seg.items[0].1, seg.items[1].1, seg.items[2].1];
        let body_top = top_bar.bottom + 11.0;
        let (list, preview) = if tier == LayoutTier::ExtraLarge {
            let gap = 12.0;
            let list_w = (area.right - area.left + gap) * (7.0 / 12.0) - gap;
            (
                rect(area.left, body_top, area.left + list_w, area.bottom),
                Some(rect(area.left + list_w + gap, body_top, area.right, area.bottom)),
            )
        } else {
            (rect(area.left, body_top, area.right, area.bottom), None)
        };
        Self {
            top_bar,
            seg_rects,
            list,
            preview,
        }
    }

    fn filter(&self, index: usize) -> D2D_RECT_F {
        self.seg_rects[index.min(2)]
    }

    pub(super) fn copy(&self) -> D2D_RECT_F {
        if let Some(preview) = self.preview {
            rect(
                preview.left + 14.0,
                preview.bottom - 42.0,
                preview.right - 14.0,
                preview.bottom - 14.0,
            )
        } else {
            self.row_copy(0)
        }
    }

    fn row_copy(&self, index: usize) -> D2D_RECT_F {
        let r = self.row(index);
        let cy = (r.top + r.bottom) * 0.5;
        rect(r.right - 89.0, cy - 8.5, r.right - 14.0, cy + 8.5)
    }

    fn inbox_window(&self) -> D2D_RECT_F {
        let r = self.top_bar;
        rect(
            (r.right - 124.0).max(self.seg_rects[2].right + 60.0),
            r.top,
            r.right,
            r.bottom,
        )
    }

    fn refresh(&self) -> D2D_RECT_F {
        let r = self.inbox_window();
        rect(r.left - 24.0, r.top, r.left, r.bottom)
    }

    fn next_account(&self) -> D2D_RECT_F {
        let r = self.refresh();
        rect(r.left - 24.0, r.top, r.left, r.bottom)
    }

    fn row_height(&self) -> f32 {
        // 标准档保留四封完整邮件，避免最后一封被底栏裁切。
        ((self.list.bottom - self.list.top) / 4.0).clamp(38.0, 49.0)
    }

    fn row(&self, index: usize) -> D2D_RECT_F {
        let y = self.list.top + index as f32 * self.row_height();
        rect(self.list.left, y, self.list.right, y + self.row_height() - 2.0)
    }

    fn capacity(&self, count: usize) -> usize {
        let height = self.list.bottom - self.list.top;
        let pager = if count as f32 * self.row_height() > height {
            24.0
        } else {
            0.0
        };
        ((height - pager) / self.row_height()).floor().max(1.0) as usize
    }

    fn pager(&self, next: bool) -> D2D_RECT_F {
        let center = (self.list.left + self.list.right) * 0.5;
        let x = if next { center + 27.0 } else { center - 51.0 };
        let y = self.list.bottom - 20.0;
        rect(x, y, x + 24.0, y + 19.0)
    }
}

struct Rows<'a> {
    entries: Vec<&'a lumi_core::event::MailPreview>,
    page: usize,
    pages: usize,
}

impl<'a> Rows<'a> {
    fn selected(&self, state: &IslandState) -> Option<&'a MailPreview> {
        if let Some(PanelDetail::Mail(detail)) = &state.panel_detail
            && let Some(entry) = self.entries.iter().find(|e| e.key == detail.summary.key)
        {
            return Some(*entry);
        }
        self.entries.first().copied()
    }

    fn status(&self, state: &IslandState) -> Option<&'static str> {
        let snapshot = &state.mailbox.snapshot;
        if state.mailbox.loading {
            Some("正在读取邮件…")
        } else if snapshot.unavailable {
            Some("读取失败，可刷新重试")
        } else if snapshot.accounts.is_empty() {
            Some("请在设置中心关联邮箱")
        } else if self.entries.is_empty() {
            Some(match state.mailbox.filter {
                MailFilter::All => "暂无邮件",
                MailFilter::Verification => "暂无验证码邮件",
                MailFilter::Other => "暂无其他邮件",
            })
        } else {
            None
        }
    }

    fn new(layout: &MailLayout, state: &'a IslandState, now: Instant) -> Self {
        let entries: Vec<_> = state.mailbox.entries(state.pending_otp(now)).collect();
        let capacity = layout.capacity(entries.len());
        let pages = entries.len().div_ceil(capacity).max(1);
        let page = state.mailbox.page.min(pages - 1);
        Self {
            entries: entries.into_iter().skip(page * capacity).take(capacity).collect(),
            page,
            pages,
        }
    }
}

pub(super) fn hit(
    area: D2D_RECT_F,
    tier: LayoutTier,
    state: &IslandState,
    x: f32,
    y: f32,
) -> Option<IslandHit> {
    let layout = MailLayout::new(area, tier);
    let now = Instant::now();
    for (index, (filter, _)) in FILTERS.into_iter().enumerate() {
        if contains(layout.filter(index), x, y) {
            return Some(IslandHit::MailFilter(filter));
        }
    }
    if contains(layout.inbox_window(), x, y) {
        return Some(IslandHit::OpenMailboxWindow);
    }
    if state.mailbox.loading {
        return None;
    }
    if contains(layout.refresh(), x, y) {
        return Some(IslandHit::RefreshMailbox);
    }
    if state.mailbox.snapshot.accounts.len() > 1 && contains(layout.next_account(), x, y) {
        return Some(IslandHit::NextMailboxAccount);
    }
    let rows = Rows::new(&layout, state, now);
    if rows.status(state).is_some() {
        return (state.mailbox.snapshot.accounts.is_empty()
            && state.pending_otp(now).is_some()
            && contains(layout.copy(), x, y))
        .then_some(IslandHit::CopyOtp);
    }
    let code = matching_code(state, now);
    if layout.preview.is_some()
        && contains(layout.copy(), x, y)
        && rows
            .selected(state)
            .is_some_and(|entry| code.is_some_and(|(key, _)| key == entry.key))
    {
        return Some(IslandHit::CopyOtp);
    }
    if rows.page > 0 && contains(layout.pager(false), x, y) {
        return Some(IslandHit::MailListPage(rows.page - 1));
    }
    if rows.page + 1 < rows.pages && contains(layout.pager(true), x, y) {
        return Some(IslandHit::MailListPage(rows.page + 1));
    }
    for (index, entry) in rows.entries.iter().enumerate() {
        if code.is_some_and(|(key, _)| key == entry.key) && contains(layout.row_copy(index), x, y) {
            return Some(IslandHit::CopyOtp);
        }
        if contains(layout.row(index), x, y) {
            return Some(IslandHit::OpenMail(entry.key.clone()));
        }
    }
    None
}

pub(super) fn draw(
    canvas: &Canvas,
    state: &IslandState,
    area: D2D_RECT_F,
    tier: LayoutTier,
    palette: &Palette,
) -> Result<()> {
    let layout = MailLayout::new(area, tier);
    let now = Instant::now();
    let seg = primitives::SegmentedControl::new(area.left, area.top, &["全部邮件", "验证码", "其他"]);
    let active_idx = FILTERS
        .iter()
        .position(|&(f, _)| f == state.mailbox.filter)
        .unwrap_or(0);
    let hovered_seg = match state.hovered_hit {
        Some(IslandHit::MailFilter(f)) => FILTERS.iter().position(|&(cand, _)| cand == f),
        _ => None,
    };
    seg.draw(canvas, active_idx, active_idx as f32, hovered_seg, palette)?;

    let snapshot = &state.mailbox.snapshot;
    let refresh = layout.refresh();
    let inbox = layout.inbox_window();
    let next = layout.next_account();
    let multiple = snapshot.accounts.len() > 1;
    let heading = snapshot
        .accounts
        .get(snapshot.account_index)
        .map_or("收件箱", String::as_str);
    // 地址本身是收件箱入口，刷新和切换账号保留独立点击区域。
    let hovered = state.hovered_hit == Some(IslandHit::OpenMailboxWindow);
    canvas.label_right(
        &masked_account(heading),
        inbox,
        11.0,
        if hovered { palette.accent } else { palette.muted },
    )?;
    if !state.mailbox.loading {
        for (bounds, label, action) in [
            (refresh, "↻", IslandHit::RefreshMailbox),
            (next, "›", IslandHit::NextMailboxAccount),
        ] {
            if action == IslandHit::NextMailboxAccount && !multiple {
                continue;
            }
            let hover = state.hovered_hit.as_ref() == Some(&action);
            canvas.label(
                label,
                bounds,
                12.0,
                if hover { palette.accent } else { palette.muted },
            )?;
        }
    }

    let rows = Rows::new(&layout, state, now);
    if let Some(status) = rows.status(state) {
        if !state.mailbox.loading
            && snapshot.accounts.is_empty()
            && let Some(alert) = state.pending_otp(now)
        {
            let copy_rect = layout.copy();
            let c_hover = state.hovered_hit == Some(IslandHit::CopyOtp);
            canvas.solid_round_rect(
                rounded(copy_rect, (copy_rect.bottom - copy_rect.top) * 0.5),
                if c_hover {
                    palette.accent
                } else {
                    palette.accent_soft
                },
            )?;
            let label = format!("复制 {}", alert.code);
            canvas.label(
                &label,
                copy_rect,
                9.5,
                if c_hover {
                    rgb(255, 255, 255)
                } else {
                    palette.accent
                },
            )?;
        }
        return canvas.label(status, layout.list, 11.5, palette.muted);
    }

    let code = matching_code(state, now);
    let selected = rows.selected(state);
    for (index, entry) in rows.entries.iter().enumerate() {
        let row = layout.row(index);
        let cy = (row.top + row.bottom) * 0.5;
        let alert = code.filter(|(key, _)| *key == entry.key).map(|(_, alert)| alert);
        let hover = matches!(&state.hovered_hit, Some(IslandHit::OpenMail(key)) if key == &entry.key);
        let selected_xl = layout.preview.is_some() && selected.is_some_and(|e| e.key == entry.key);
        if selected_xl {
            canvas.solid_round_rect(rounded(row, primitives::ROW_RADIUS), palette.surface_2)?;
        } else {
            primitives::draw_list_row(canvas, row, false, hover, palette)?;
        }
        let dot_color = if entry.verification || alert.is_some() {
            palette.amber
        } else if entry.unread {
            palette.blue
        } else {
            palette.subtle
        };
        canvas.fill_circle(
            D2D_POINT_2F {
                x: row.left + 13.0,
                y: cy - 7.0,
            },
            2.8,
            dot_color,
        )?;
        let has_copy = alert.is_some();
        let copy_rect = layout.row_copy(index);
        let text_right = if has_copy {
            copy_rect.left - 8.0
        } else {
            row.right - 8.0
        };
        let left = row.left + 22.0;
        let subject = if entry.subject.is_empty() {
            "（无主题）"
        } else {
            &entry.subject
        };
        canvas.label_left(
            subject,
            rect(left, cy - 15.0, text_right, cy + 1.0),
            12.0,
            palette.ink,
        )?;
        let sub_text = if entry.date.is_empty() {
            entry.sender.clone()
        } else {
            format!("{} · {}", entry.sender, entry.date)
        };
        canvas.label_left_regular(
            &sub_text,
            rect(left, cy + 2.0, text_right, cy + 16.0),
            10.0,
            palette.muted,
        )?;
        if let Some(alert) = alert {
            let c_hover = state.hovered_hit == Some(IslandHit::CopyOtp);
            canvas.solid_round_rect(
                rounded(copy_rect, (copy_rect.bottom - copy_rect.top) * 0.5),
                if c_hover {
                    palette.accent
                } else {
                    palette.accent_soft
                },
            )?;
            let label = format!("复制 {}", alert.code);
            canvas.label(
                &label,
                copy_rect,
                9.5,
                if c_hover {
                    rgb(255, 255, 255)
                } else {
                    palette.accent
                },
            )?;
        }
    }

    if let (Some(preview), Some(first)) = (layout.preview, selected) {
        primitives::draw_soft_card(canvas, preview, palette)?;
        let pad = 14.0;
        let left = preview.left + pad;
        let right = preview.right - pad;
        let subject = if first.subject.is_empty() {
            "（无主题）"
        } else {
            &first.subject
        };
        canvas.label_left(
            subject,
            rect(left, preview.top + 12.0, right, preview.top + 32.0),
            12.5,
            palette.ink,
        )?;
        let meta = if first.date.is_empty() {
            first.sender.clone()
        } else {
            format!("{} · {}", first.sender, first.date)
        };
        canvas.label_left_regular(
            &meta,
            rect(left, preview.top + 33.0, right, preview.top + 49.0),
            10.0,
            palette.muted,
        )?;
        let body = match &state.panel_detail {
            Some(PanelDetail::Mail(detail)) if detail.summary.key == first.key => body_text(&detail.body),
            _ => "点击左侧邮件读取正文",
        };
        let alert = code.filter(|(key, _)| *key == first.key);
        let bottom = preview.bottom - if alert.is_some() { 50.0 } else { 14.0 };
        let bounds = rect(left, preview.top + 56.0, right, bottom);
        canvas.with_clip(bounds, || canvas.paragraph(body, bounds, 12.0, palette.ink80))?;
        if let Some((_, alert)) = alert {
            let btn = layout.copy();
            let c_hover = state.hovered_hit == Some(IslandHit::CopyOtp);
            canvas.solid_round_rect(
                rounded(btn, 10.0),
                if c_hover { palette.blue } else { palette.accent },
            )?;
            canvas.label(
                &format!("一键复制验证码 {}", alert.code),
                btn,
                11.5,
                rgb(255, 255, 255),
            )?;
        }
    }

    if rows.pages > 1 {
        let previous = layout.pager(false);
        let next = layout.pager(true);
        if rows.page > 0 {
            chip(
                canvas,
                state,
                palette,
                previous,
                "‹",
                IslandHit::MailListPage(rows.page - 1),
                false,
            )?;
        }
        if rows.page + 1 < rows.pages {
            chip(
                canvas,
                state,
                palette,
                next,
                "›",
                IslandHit::MailListPage(rows.page + 1),
                false,
            )?;
        }
        canvas.label(
            &format!("{}/{}", rows.page + 1, rows.pages),
            rect(previous.right, next.top, next.left, next.bottom),
            10.0,
            palette.muted,
        )?;
    }
    Ok(())
}

fn body_text(body: &MailBody) -> &str {
    match body {
        MailBody::Loading => "正在读取邮件…",
        MailBody::Text(body) if body.trim().is_empty() => "此邮件没有可预览的文本",
        MailBody::Text(body) => body.as_str(),
        MailBody::Unavailable => "无法读取邮件，请返回后重试",
    }
}

pub(super) fn draw_detail(
    canvas: &Canvas,
    state: &IslandState,
    layout: &Layout,
    palette: &Palette,
    detail: &MailDetail,
) -> Result<()> {
    let back = panel_back(layout);
    chip(
        canvas,
        state,
        palette,
        back,
        "‹ 返回",
        IslandHit::BackToPanel,
        false,
    )?;
    let a = layout.content;
    let card = rect(a.left, back.bottom + 8.0, a.right, a.bottom - 4.0);
    canvas.solid_round_rect(rounded(card, 12.0), palette.chip)?;
    let left = card.left + 12.0;
    let right = card.right - 12.0;
    let entry = &detail.summary;
    let subject = if entry.subject.is_empty() {
        "（无主题）"
    } else {
        &entry.subject
    };
    canvas.label_left(
        subject,
        rect(left, card.top + 4.0, right, card.top + 26.0),
        14.0,
        palette.ink,
    )?;
    canvas.label_left_regular(
        &entry.sender,
        rect(left, card.top + 26.0, right - 108.0, card.top + 44.0),
        10.0,
        palette.muted,
    )?;
    canvas.label_right(
        &entry.date,
        rect(right - 104.0, card.top + 26.0, right, card.top + 44.0),
        10.0,
        palette.muted,
    )?;
    let body = body_text(&detail.body);
    canvas.paragraph(
        body,
        rect(left, card.top + 49.0, right, card.bottom - 9.0),
        11.5,
        palette.ink80,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_core::event::MailboxPreview;

    fn sample_inbox(size: lumi_core::config::IslandExpandedSize, style: &str) -> IslandState {
        let config = Island {
            expanded_size: size,
            style: style.into(),
            ..Island::default()
        };
        let mut state = IslandState::new(&config);
        state.set_mode(IslandMode::Expanded);
        state.select_page(IslandPage::Mail);
        let now = Instant::now();
        let entries = [
            ("Lumi 账号登录验证码：482916", "Lumi 账号安全", "23:18", true),
            ("网易邮箱账号安全通知", "网易邮箱账号安全", "12-22 10:01", false),
            ("新设备登录提醒", "网易邮箱账号安全", "12-21 22:04", false),
            ("GitHub 二次验证代码 903114", "GitHub", "12-21 18:40", true),
        ];
        state.update_mailbox(
            MailboxPreview {
                accounts: vec!["zxn***@163.com".into()],
                entries: entries
                    .iter()
                    .enumerate()
                    .map(|(i, &(subject, sender, date, verification))| MailPreview {
                        key: i.to_string(),
                        subject: subject.into(),
                        sender: sender.into(),
                        date: date.into(),
                        verification,
                        unread: true,
                    })
                    .collect(),
                ..Default::default()
            },
            now,
        );
        state.show_otp(
            OtpAlert {
                source: "test".into(),
                code: "482916".into(),
                subject: entries[0].0.into(),
                sender: entries[0].1.into(),
                expires_secs: 60,
                account_label: "zxn***@163.com".into(),
                uid: None,
            },
            now,
        );
        state.advance(std::time::Duration::from_secs(2));
        state
    }

    #[test]
    fn mail_presets_keep_four_rows_and_only_copy_the_matching_code() {
        use lumi_core::config::IslandExpandedSize::*;
        for size in [Standard, Large, ExtraLarge] {
            for style in ["capsule", "notch"] {
                let mut state = sample_inbox(size, style);
                let (w, h) = state.expanded_size_dips();
                let layout = Layout::new(w, h, &state);
                let mail = MailLayout::new(layout.content, layout.tier);
                let hit_at = |r: D2D_RECT_F, state: &IslandState| {
                    hit_test(w, h, (r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5, state)
                };
                assert!(mail.row(3).bottom <= layout.content.bottom);
                assert_eq!(Rows::new(&mail, &state, Instant::now()).entries.len(), 4);
                assert_eq!(hit_at(mail.row_copy(0), &state), Some(IslandHit::CopyOtp));
                assert_eq!(
                    hit_at(mail.row_copy(3), &state),
                    Some(IslandHit::OpenMail("3".into()))
                );
                assert_eq!(
                    hit_at(mail.inbox_window(), &state),
                    Some(IslandHit::OpenMailboxWindow)
                );
                assert_eq!(hit_at(mail.refresh(), &state), Some(IslandHit::RefreshMailbox));
                if mail.preview.is_some() {
                    assert!(state.open_mail("0"));
                    assert!(state.update_mail_detail(
                        "0",
                        Some("您正在登录 Lumi 桌面端，验证码 482916，5 分钟内有效，请勿泄露给他人。".into())
                    ));
                    assert_eq!(hit_at(mail.copy(), &state), Some(IslandHit::CopyOtp));
                }
                if mail.preview.is_some() {
                    assert_eq!(hit_at(mail.row(2), &state), Some(IslandHit::OpenMail("2".into())));
                    assert!(state.open_mail("2"));
                    assert!(!state.update_mail_detail("0", Some("旧正文".into())));
                    assert_ne!(hit_at(mail.copy(), &state), Some(IslandHit::CopyOtp));
                }
                state.select_mail_filter(MailFilter::Other);
                assert!(state.panel_detail.is_none());
                assert_eq!(
                    hit_at(mail.row_copy(0), &state),
                    Some(IslandHit::OpenMail("1".into()))
                );
            }
        }
    }

    #[test]
    fn ambiguous_or_expired_alert_is_never_attached_to_another_message() {
        let mut state = sample_inbox(lumi_core::config::IslandExpandedSize::Standard, "notch");
        let now = Instant::now();
        assert!(matching_code(&state, now + std::time::Duration::from_secs(61)).is_none());
        state.mailbox.snapshot.accounts[0] = "另一邮箱".into();
        assert!(matching_code(&state, now).is_none());
        state.mailbox.snapshot.accounts[0] = "zxn***@163.com".into();
        let mut duplicate = state.mailbox.snapshot.entries[0].clone();
        duplicate.key = "duplicate".into();
        state.mailbox.snapshot.entries.push(duplicate);
        assert!(matching_code(&state, now).is_none());
        assert_eq!(masked_account("abcdef@example.org"), "abc***@example.org");
    }

    #[test]
    fn pagination_reserves_space_only_when_needed() {
        for (tier, width, height) in [
            (LayoutTier::Standard, 490., 208.),
            (LayoutTier::Large, 650., 272.),
            (LayoutTier::ExtraLarge, 790., 328.),
        ] {
            let layout = MailLayout::new(rect(0., 0., width, height), tier);
            let capacity = layout.capacity(20);
            assert!(capacity >= 3);
            assert!(layout.row(capacity - 1).bottom < layout.pager(true).top);
            assert!(layout.capacity(4) >= 4);
        }
    }

    #[test]
    fn mailbox_filters_rows_and_keeps_the_list_position_after_preview() {
        let mut state = IslandState::new(&Island::default());
        state.set_mode(IslandMode::Expanded);
        state.select_page(IslandPage::Mail);
        let now = Instant::now();
        assert_eq!(state.sync_mailbox_visibility(true, now), Some(0));
        assert_eq!(state.sync_mailbox_visibility(true, now), None);
        state.update_mailbox(
            MailboxPreview {
                accounts: vec!["测试邮箱".into()],
                entries: (0..15)
                    .map(|index| MailPreview {
                        key: index.to_string(),
                        subject: format!("邮件 {index}"),
                        sender: "sender@example.com".into(),
                        date: String::new(),
                        unread: true,
                        verification: index % 2 == 0,
                    })
                    .collect(),
                ..MailboxPreview::default()
            },
            now,
        );

        let (width, height) = state.expanded_size_dips();
        let area = Layout::new(width, height, &state).content;
        let layout = MailLayout::new(area, LayoutTier::Standard);
        let hit_at = |bounds: D2D_RECT_F, state: &IslandState| {
            hit(
                area,
                LayoutTier::Standard,
                state,
                bounds.left + 4.0,
                bounds.top + 4.0,
            )
        };
        assert_eq!(
            hit_at(layout.filter(1), &state),
            Some(IslandHit::MailFilter(MailFilter::Verification))
        );
        state.select_mail_filter(MailFilter::Verification);
        assert_eq!(
            hit_at(layout.row(1), &state),
            Some(IslandHit::OpenMail("2".into()))
        );
        assert_eq!(
            hit_at(layout.pager(true), &state),
            Some(IslandHit::MailListPage(1))
        );
        state.select_mail_list_page(1);
        let Some(IslandHit::OpenMail(key)) = hit_at(layout.row(0), &state) else {
            panic!("expected a message on the second page");
        };
        assert!(state.open_mail(&key));
        assert!(!state.update_mail_detail("other", Some("不相关正文".into())));
        assert!(state.update_mail_detail(&key, Some("邮件正文".into())));
        state.close_panel_detail();
        assert_eq!(
            hit_at(layout.row(0), &state),
            Some(IslandHit::OpenMail(key.clone()))
        );
        assert!(state.open_mail(&key));
        state.set_panel_page(false);
        assert!(!state.update_mail_detail(&key, Some("邮件正文".into())));
        state.select_mail_filter(MailFilter::Other);
        assert_eq!(
            hit_at(layout.row(0), &state),
            Some(IslandHit::OpenMail("1".into()))
        );
    }
}
