use super::*;
use lumi_sdk::{
    SlotSurface,
    slots::{IconRef, PublishedSlot, SlotContent, SlotKey},
};

pub(super) fn draw_icon(
    canvas: &Canvas,
    state: &IslandState,
    key: &SlotKey,
    icon: &IconRef,
    area: D2D_RECT_F,
    ink: D2D1_COLOR_F,
) -> Result<()> {
    if let IconRef::Asset(_) = icon
        && let Some(artwork) = state.slot_icons.get(key)
    {
        let bitmap = canvas.artwork_bitmap(artwork)?;
        let scale = ((area.right - area.left) / artwork.width as f32)
            .min((area.bottom - area.top) / artwork.height as f32);
        let width = artwork.width as f32 * scale;
        let height = artwork.height as f32 * scale;
        let left = (area.left + area.right - width) / 2.0;
        let top = (area.top + area.bottom - height) / 2.0;
        canvas.draw_bitmap(&bitmap, rect(left, top, left + width, top + height));
        return Ok(());
    }
    let glyph = match icon {
        IconRef::Builtin(name) => match name.as_str() {
            "wechat" => "微",
            "qq" => "QQ",
            "mail" => "✉",
            "sparkle" => "✦",
            _ => "•",
        },
        IconRef::Asset(_) => "•",
    };
    canvas.label(glyph, area, 11.0, ink)
}

pub(super) fn draw_side_badges(
    canvas: &Canvas,
    frame: &IslandFrame,
    state: &IslandState,
) -> Result<()> {
    let palette = Palette::new(state.light_mode);
    let mut tip = None;
    for (item, area) in frame.side_badges(state) {
        let SlotContent::Badge(badge) = &item.content else {
            continue;
        };
        let hit = IslandHit::PluginSlot(item.key.clone());
        let hovered = state.hovered_hit.as_ref() == Some(&hit);
        let color = badge
            .accent
            .map_or(palette.accent, |[r, g, b]| rgb(r, g, b));
        canvas.solid_round_rect(rounded(area, 10.0), palette.fill)?;
        if badge.pulse || hovered {
            let wave = (1.0 - (state.badge_phase * std::f32::consts::TAU).cos()) * 0.5;
            let alpha = if hovered { 0.4 } else { 0.12 + wave * 0.25 };
            canvas.solid_round_rect(rounded(area, 10.0), with_alpha(color, alpha))?;
        }
        draw_icon(
            canvas,
            state,
            &item.key,
            &badge.icon,
            rect(
                area.left + 5.0,
                area.top + 5.0,
                area.right - 5.0,
                area.bottom - 5.0,
            ),
            palette.ink,
        )?;
        if badge.unread > 0 {
            let count = unread_text(badge.unread);
            let corner = rect(area.right - 16.0, area.top, area.right, area.top + 12.0);
            canvas.solid_round_rect(rounded(corner, 6.0), palette.rose)?;
            canvas.label(&count, corner, 8.0, palette.fill)?;
        }
        if hovered {
            tip = Some((badge.label.as_str(), area));
        }
    }
    if let Some((label, area)) = tip {
        let width = (label.chars().count() as f32 * 11.0 + 16.0).min(frame.surface_width);
        let left = (area.left + (SIDE_BADGE_SIZE - width) / 2.0)
            .clamp(0.0, (frame.surface_width - width).max(0.0));
        let tip = rect(left, area.bottom + 5.0, left + width, area.bottom + 27.0);
        canvas.solid_round_rect(rounded(tip, 7.0), palette.fill)?;
        canvas.label(label, tip, 11.0, palette.ink)?;
    }
    Ok(())
}

fn unread_text(unread: u32) -> Cow<'static, str> {
    if unread > 99 {
        "99+".into()
    } else {
        unread.to_string().into()
    }
}

pub(super) enum RecentNotice<'a> {
    System(usize, &'a IslandToast),
    Plugin(&'a PublishedSlot),
}

impl RecentNotice<'_> {
    pub(super) fn hit(&self) -> IslandHit {
        match self {
            Self::System(index, _) => IslandHit::OpenNoticeDetail(*index),
            Self::Plugin(item) => slots::hit_item(item),
        }
    }
}

/// 过滤系统输入法中英文切换等高频噪音通知。
fn is_noise_toast(toast: &IslandToast) -> bool {
    const PATTERNS: &[&str] = &[
        "输入法",
        "中/英",
        "切换为中文",
        "切换为英文",
        "微软拼音",
        "IME",
    ];
    PATTERNS
        .iter()
        .any(|pat| toast.title.contains(pat) || toast.detail.contains(pat))
}

/// 保留一个系统通知位置，其余位置由生效的插件通知与系统记录依次填充（自动过滤输入法噪音）。
pub(super) fn recent_notices(state: &IslandState) -> impl Iterator<Item = RecentNotice<'_>> {
    let mut plugins = state
        .slots
        .on_surface(SlotSurface::CompanionFeed)
        .filter(|item| matches!(item.content, SlotContent::FeedItem(_)))
        .map(RecentNotice::Plugin);
    let mut system = state
        .recent_toasts
        .iter()
        .enumerate()
        .filter(|(_, toast)| !is_noise_toast(toast))
        .map(|(index, toast)| RecentNotice::System(index, toast));
    let first = [plugins.next(), plugins.next()];
    first
        .into_iter()
        .flatten()
        .chain(system.by_ref().next())
        .chain(plugins)
        .chain(system)
        .take(3)
}

pub(super) fn draw_notice(
    canvas: &Canvas,
    state: &IslandState,
    palette: &Palette,
    row: D2D_RECT_F,
    index: usize,
    notice: RecentNotice<'_>,
) -> Result<()> {
    let hit = notice.hit();
    let interactive = hit != IslandHit::PluginSurface;
    if interactive && state.hovered_hit.as_ref() == Some(&hit) {
        primitives::draw_list_row(canvas, row, false, true, palette)?;
    }
    let (title, detail, time, unread) = match notice {
        RecentNotice::Plugin(slot) => {
            let SlotContent::FeedItem(item) = &slot.content else {
                return Ok(());
            };
            let color = item.accent.map_or(palette.ink, |[r, g, b]| rgb(r, g, b));
            draw_icon(
                canvas,
                state,
                &slot.key,
                &item.icon,
                rect(row.left + 2.0, row.top, row.left + 16.0, row.bottom),
                color,
            )?;
            (
                item.title.as_str(),
                item.detail.as_str(),
                item.time_text.as_str(),
                item.unread,
            )
        }
        RecentNotice::System(_, toast) => {
            if state.island_icon_nav {
                // 系统通知只提供标题和详情，没有来源图标时取标题首字。
                let badge = rect(row.left + 6.0, row.top + 4.5, row.left + 20.0, row.top + 18.5);
                let color = [palette.emerald, palette.blue, palette.accent][index.min(2)];
                canvas.solid_round_rect(rounded(badge, 3.0), color)?;
                let initial = toast.title.trim().chars().next().unwrap_or('信');
                canvas.label(&initial.to_string(), badge, 9.0, rgb(255, 255, 255))?;
            } else {
                let dot = rect(
                    row.left + 6.0,
                    row.top + 7.5,
                    row.left + 10.0,
                    row.top + 11.5,
                );
                canvas.solid_round_rect(
                    rounded(dot, 2.0),
                    if index == 0 {
                        palette.blue
                    } else {
                        palette.muted
                    },
                )?;
            }
            (toast.title.as_str(), toast.detail.as_str(), "", 0)
        }
    };
    let arrow = rect(row.right - 19.0, row.top, row.right, row.bottom);
    let mut right = arrow.left;
    if unread > 0 {
        canvas.label(
            &unread_text(unread),
            rect(right - 23.0, row.top, right, row.bottom),
            10.0,
            palette.accent,
        )?;
        right -= 23.0;
    }
    if !time.is_empty() {
        let width =
            (time.chars().count() as f32 * 5.5 + 4.0).min((right - row.left - 64.0).max(0.0));
        if width > 0.0 {
            canvas.label(
                time,
                rect(right - width, row.top, right, row.bottom),
                9.0,
                palette.muted,
            )?;
            right -= width;
        }
    }
    let text = if detail.is_empty() {
        Cow::Borrowed(title)
    } else {
        format!("{title} · {detail}").into()
    };
    canvas.label_left_regular(
        &text,
        rect(row.left + if state.island_icon_nav { 26.0 } else { 18.0 }, row.top, right, row.bottom),
        11.0,
        if state.island_icon_nav && index == 0 {
            palette.ink
        } else if index == 0 || state.island_icon_nav {
            palette.ink80
        } else {
            palette.muted
        },
    )?;
    if interactive {
        canvas.label("›", arrow, 12.0, palette.muted)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_sdk::{
        SlotMode, SlotSpec,
        slots::{BadgeContent, FeedItemContent, SlotAddress},
    };

    fn item(slot: &str, id: &str, surface: SlotSurface, content: SlotContent) -> PublishedSlot {
        PublishedSlot {
            key: SlotKey {
                plugin_id: "fixture".into(),
                generation: 7,
                address: SlotAddress {
                    slot_id: slot.into(),
                    item_id: id.into(),
                },
            },
            spec: SlotSpec {
                id: slot.into(),
                surface: Some(surface),
                tab_title: None,
                group: "notify".into(),
                mode: SlotMode::Preemptive,
                priority: 0,
                template: String::new(),
                duration_ms: None,
                ttl_ms: None,
                action: Some("open".into()),
                extra_actions: Vec::new(),
            },
            content,
            expires: None,
            reaction: None,
        }
    }

    #[test]
    fn explicit_tabs_follow_live_groups_and_preserve_the_selected_group() {
        let status = || SlotContent::Status {
            title: "Test".into(),
            detail: String::new(),
        };
        let mut first = item("first", "one", SlotSurface::PanelTab, status());
        first.spec.group = "first".into();
        let mut second = item("second", "two", SlotSurface::PanelTab, status());
        second.spec.group = "second".into();
        second.spec.tab_title = Some("Second".into());
        let now = Instant::now();
        let mut state = IslandState::new(&Island::default());
        let builtins = state.page_count();
        state.replace_slots(vec![first, second.clone()], now);
        assert_eq!(state.page_count(), builtins + 2);
        state.select_panel_page(builtins + 1);
        assert_eq!(
            state.plugin_tab(state.panel_page()).unwrap().title,
            "Second"
        );
        state.replace_slots(vec![second.clone()], now);
        assert_eq!(state.panel_page(), builtins);
        assert_eq!(
            state.plugin_tab_items(builtins).next().unwrap().key,
            second.key
        );
        state.replace_slots(Vec::new(), now);
        assert_eq!(state.page_count(), builtins);
        assert!(state.panel_page() < builtins);
    }

    #[test]
    fn badges_at_high_dpi_and_feed_rows_keep_their_action_identity() {
        let badge = |id: &str| {
            item(
                "badge",
                id,
                SlotSurface::NotchSide,
                SlotContent::Badge(BadgeContent {
                    icon: IconRef::Builtin(id.into()),
                    label: id.into(),
                    unread: 1,
                    pulse: true,
                    accent: None,
                }),
            )
        };
        let feed = item(
            "recent",
            "wechat-1024",
            SlotSurface::CompanionFeed,
            SlotContent::FeedItem(FeedItemContent {
                icon: IconRef::Builtin("wechat".into()),
                title: "微信".into(),
                detail: "新消息".into(),
                time_text: "11:05".into(),
                unread: 1,
                accent: None,
            }),
        );
        let mut state = IslandState::new(&Island::default());
        let now = Instant::now();
        let qq = badge("qq");
        let wechat = badge("wechat");
        state.replace_slots(vec![qq.clone(), wechat.clone(), feed.clone()], now);
        assert_eq!(state.mode(), IslandMode::Idle);

        let monitor = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };
        let frame = IslandFrame::new(monitor, 144, &state);
        let regions: Vec<_> = frame.side_hit_bounds(&state).collect();
        assert_eq!(regions.len(), 2);
        for ([left, top, right, bottom], item) in regions.iter().copied().zip([qq, wechat]) {
            assert_eq!(
                frame.hit_test((left + right) / 2.0, (top + bottom) / 2.0, &state),
                Some(IslandHit::PluginSlot(item.key))
            );
        }
        assert_eq!(
            frame.hit_test((regions[0][2] + regions[1][0]) / 2.0, 15.0, &state),
            None
        );

        state.show_toast(IslandToast {
            title: "输入法".into(),
            detail: "中文输入".into(),
            expires_at: now,
        });
        state.show_toast(IslandToast {
            title: "系统通知".into(),
            detail: "收到新消息".into(),
            expires_at: now,
        });
        let card = rect(0.0, 0.0, 220.0, 88.0);
        assert_eq!(
            recent_notice_hit(card, &state, None, 20.0, 30.0),
            Some(IslandHit::PluginSlot(feed.key))
        );
        // 输入法噪音通知已被自动过滤，命中应直接指向有效的系统通知（索引 0 为最新一条）
        assert_eq!(
            recent_notice_hit(card, &state, None, 20.0, 50.0),
            Some(IslandHit::OpenNoticeDetail(0))
        );
    }
}
