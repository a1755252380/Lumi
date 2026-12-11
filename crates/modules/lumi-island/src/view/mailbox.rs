use super::*;
use crate::mailbox::{MailBody, MailDetail};

const FILTERS: [(MailFilter, &str); 3] = [
    (MailFilter::All, "全部邮件"),
    (MailFilter::Verification, "验证码"),
    (MailFilter::Other, "其他邮件"),
];
const ROW_HEIGHT: f32 = 28.0;

pub(super) struct MailLayout {
    sidebar: D2D_RECT_F,
    list: D2D_RECT_F,
}

impl MailLayout {
    pub(super) fn new(area: D2D_RECT_F) -> Self {
        let split = area.left + ((area.right - area.left) * 0.26).clamp(92.0, 126.0);
        Self {
            sidebar: rect(area.left, area.top + 4.0, split, area.bottom - 4.0),
            list: rect(split + 8.0, area.top + 4.0, area.right, area.bottom - 4.0),
        }
    }

    fn filter(&self, index: usize) -> D2D_RECT_F {
        let y = self.sidebar.top + 8.0 + index as f32 * 25.0;
        rect(
            self.sidebar.left + 8.0,
            y,
            self.sidebar.right - 8.0,
            y + 22.0,
        )
    }

    pub(super) fn copy(&self) -> D2D_RECT_F {
        let y = self.filter(2).bottom + 8.0;
        rect(
            self.sidebar.left + 8.0,
            y,
            self.sidebar.right - 8.0,
            y + 28.0,
        )
    }

    fn inbox_window(&self) -> D2D_RECT_F {
        let y = self.sidebar.bottom - 31.0;
        rect(
            self.sidebar.left + 8.0,
            y,
            self.sidebar.right - 8.0,
            y + 23.0,
        )
    }

    fn refresh(&self) -> D2D_RECT_F {
        let x = self.list.right - 32.0;
        let y = self.list.top + 6.0;
        rect(x, y, x + 24.0, y + 23.0)
    }

    fn next_account(&self) -> D2D_RECT_F {
        let r = self.refresh();
        rect(r.left - 29.0, r.top, r.left - 5.0, r.bottom)
    }

    fn row(&self, index: usize) -> D2D_RECT_F {
        let y = self.list.top + 33.0 + index as f32 * ROW_HEIGHT;
        rect(
            self.list.left + 7.0,
            y,
            self.list.right - 7.0,
            y + ROW_HEIGHT - 2.0,
        )
    }

    fn capacity(&self) -> usize {
        ((self.list.bottom - self.list.top - 61.0) / ROW_HEIGHT)
            .floor()
            .max(1.0) as usize
    }

    fn pager(&self, next: bool) -> D2D_RECT_F {
        let center = (self.list.left + self.list.right) * 0.5;
        let x = if next { center + 27.0 } else { center - 51.0 };
        let y = self.list.bottom - 24.0;
        rect(x, y, x + 24.0, y + 19.0)
    }
}

struct Rows<'a> {
    entries: Vec<&'a lumi_core::event::MailPreview>,
    page: usize,
    pages: usize,
}

impl<'a> Rows<'a> {
    fn new(layout: &MailLayout, state: &'a IslandState, now: Instant) -> Self {
        let capacity = layout.capacity();
        let entries: Vec<_> = state.mailbox.entries(state.pending_otp(now)).collect();
        let pages = entries.len().div_ceil(capacity).max(1);
        let page = state.mailbox.page.min(pages - 1);
        Self {
            entries: entries
                .into_iter()
                .skip(page * capacity)
                .take(capacity)
                .collect(),
            page,
            pages,
        }
    }
}

pub(super) fn hit(area: D2D_RECT_F, state: &IslandState, x: f32, y: f32) -> Option<IslandHit> {
    let layout = MailLayout::new(area);
    let now = Instant::now();
    for (index, (filter, _)) in FILTERS.into_iter().enumerate() {
        if contains(layout.filter(index), x, y) {
            return Some(IslandHit::MailFilter(filter));
        }
    }
    if state.pending_otp(now).is_some() && contains(layout.copy(), x, y) {
        return Some(IslandHit::CopyOtp);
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
    if rows.page > 0 && contains(layout.pager(false), x, y) {
        return Some(IslandHit::MailListPage(rows.page - 1));
    }
    if rows.page + 1 < rows.pages && contains(layout.pager(true), x, y) {
        return Some(IslandHit::MailListPage(rows.page + 1));
    }
    rows.entries
        .iter()
        .enumerate()
        .find(|(index, _)| contains(layout.row(*index), x, y))
        .map(|(_, entry)| IslandHit::OpenMail(entry.key.clone()))
}

pub(super) fn draw(
    canvas: &Canvas,
    state: &IslandState,
    area: D2D_RECT_F,
    palette: &Palette,
) -> Result<()> {
    let layout = MailLayout::new(area);
    let now = Instant::now();
    canvas.solid_round_rect(rounded(layout.sidebar, 12.0), palette.chip)?;
    canvas.solid_round_rect(rounded(layout.list, 12.0), palette.chip)?;
    for (index, (filter, label)) in FILTERS.into_iter().enumerate() {
        chip(
            canvas,
            state,
            palette,
            layout.filter(index),
            label,
            IslandHit::MailFilter(filter),
            state.mailbox.filter == filter,
        )?;
    }
    if let Some(alert) = state.pending_otp(now) {
        let label = format!("{}  复制", alert.code);
        chip(
            canvas,
            state,
            palette,
            layout.copy(),
            &label,
            IslandHit::CopyOtp,
            false,
        )?;
    }
    chip(
        canvas,
        state,
        palette,
        layout.inbox_window(),
        "打开收件箱",
        IslandHit::OpenMailboxWindow,
        false,
    )?;

    let snapshot = &state.mailbox.snapshot;
    let refresh = layout.refresh();
    let next = layout.next_account();
    let multiple = snapshot.accounts.len() > 1;
    let heading = snapshot
        .accounts
        .get(snapshot.account_index)
        .map_or("收件箱", String::as_str);
    let heading_right = if multiple { next.left } else { refresh.left };
    canvas.label_left(
        heading,
        rect(
            layout.list.left + 11.0,
            refresh.top,
            heading_right - 4.0,
            refresh.bottom,
        ),
        12.0,
        palette.ink,
    )?;
    if !state.mailbox.loading {
        chip(
            canvas,
            state,
            palette,
            refresh,
            "↻",
            IslandHit::RefreshMailbox,
            false,
        )?;
        if multiple {
            chip(
                canvas,
                state,
                palette,
                next,
                "›",
                IslandHit::NextMailboxAccount,
                false,
            )?;
        }
    }
    let rows = Rows::new(&layout, state, now);
    let status = if state.mailbox.loading {
        Some("正在读取邮件…")
    } else if snapshot.unavailable {
        Some("读取失败，可刷新重试")
    } else if snapshot.accounts.is_empty() {
        Some("请在设置中心关联邮箱")
    } else if rows.entries.is_empty() {
        Some(match state.mailbox.filter {
            MailFilter::All => "暂无邮件",
            MailFilter::Verification => "暂无验证码邮件",
            MailFilter::Other => "暂无其他邮件",
        })
    } else {
        None
    };
    if let Some(status) = status {
        return canvas.label(
            status,
            rect(
                layout.list.left,
                layout.row(0).top,
                layout.list.right,
                layout.list.bottom,
            ),
            11.0,
            palette.muted,
        );
    }
    for (index, entry) in rows.entries.iter().enumerate() {
        let row = layout.row(index);
        let hover =
            matches!(&state.hovered_hit, Some(IslandHit::OpenMail(key)) if key == &entry.key);
        if hover {
            canvas.solid_round_rect(rounded(row, 6.0), palette.chip_fill(true))?;
        }
        let left = row.left + 15.0;
        if entry.unread {
            let dot = rect(
                row.left + 5.0,
                row.top + 6.0,
                row.left + 9.0,
                row.top + 10.0,
            );
            canvas.solid_round_rect(rounded(dot, 2.0), palette.blue)?;
        }
        let subject = if entry.subject.is_empty() {
            "（无主题）"
        } else {
            &entry.subject
        };
        canvas.label_left(
            subject,
            rect(left, row.top, row.right - 8.0, row.top + 14.0),
            11.0,
            palette.ink,
        )?;
        let date_left = row.right - 95.0;
        canvas.label_left_regular(
            &entry.sender,
            rect(left, row.top + 14.0, date_left - 4.0, row.bottom),
            9.5,
            palette.muted,
        )?;
        canvas.label_right(
            &entry.date,
            rect(date_left, row.top + 14.0, row.right - 8.0, row.bottom),
            9.5,
            palette.muted,
        )?;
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
    let body = match &detail.body {
        MailBody::Loading => "正在读取邮件…",
        MailBody::Text(body) if body.trim().is_empty() => "此邮件没有可预览的文本",
        MailBody::Text(body) => body.as_str(),
        MailBody::Unavailable => "无法读取邮件，请返回后重试",
    };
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
    use lumi_core::event::{MailPreview, MailboxPreview};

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
        let layout = MailLayout::new(area);
        let hit_at = |bounds: D2D_RECT_F, state: &IslandState| {
            hit(area, state, bounds.left + 4.0, bounds.top + 4.0)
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
