use lumi_sdk::{
    SlotMode, SlotSurface,
    slots::{PublishedSlot, SlotKey},
};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct SlotScheduler {
    items: Vec<PublishedSlot>,
    surfaces: BTreeMap<SlotSurface, Vec<usize>>,
    exclusive: BTreeMap<(SlotSurface, String), SlotKey>,
    selected: Option<SlotKey>,
    deadline: Option<Instant>,
    remaining: Option<Duration>,
    grid_row: usize,
    // 由状态层按插件和分组去重后同步，子页在入口网格中各占一格。
    pub(crate) launcher_tabs: usize,
    preview_empty_cells: usize,
}

impl SlotScheduler {
    pub fn replace(&mut self, mut items: Vec<PublishedSlot>, now: Instant) -> bool {
        items.sort_by(|a, b| {
            b.spec
                .priority
                .cmp(&a.spec.priority)
                .then_with(|| a.spec.resolved_surface().cmp(&b.spec.resolved_surface()))
                .then_with(|| {
                    if a.spec.resolved_surface() == SlotSurface::CompanionFeed {
                        // 宿主已按通知进入队列的时间排序，同优先级保持原顺序。
                        std::cmp::Ordering::Equal
                    } else {
                        a.key.cmp(&b.key)
                    }
                })
        });
        if self.items == items {
            return false;
        }
        self.items = items;
        self.tick(now);
        true
    }

    pub fn tick(&mut self, now: Instant) {
        self.items
            .retain(|slot| slot.expires.is_none_or(|until| until > now));
        let mut winners = BTreeMap::new();
        for item in self
            .items
            .iter()
            .filter(|item| matches!(item.spec.mode, SlotMode::Exclusive))
        {
            let group = (item.spec.resolved_surface(), item.spec.group.clone());
            let current = winners.entry(group.clone()).or_insert(item);
            if current.spec.priority == item.spec.priority
                && self.exclusive.get(&group) == Some(&item.key)
            {
                *current = item;
            }
        }
        self.exclusive = winners
            .into_iter()
            .map(|(group, item)| (group, item.key.clone()))
            .collect();

        let mut surfaces = BTreeMap::<_, Vec<_>>::new();
        for (index, item) in self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| self.is_active(item))
        {
            surfaces
                .entry(item.spec.resolved_surface())
                .or_default()
                .push(index);
        }
        self.surfaces = surfaces;

        if self.queue_item().is_none() {
            self.selected = self
                .items
                .iter()
                .find(|item| {
                    item.spec.mode == SlotMode::Queued
                        && item.spec.resolved_surface() == SlotSurface::NotchCompact
                })
                .map(|item| item.key.clone());
            self.deadline = None;
            self.remaining = None;
        }
        if self.preemptive().is_some() {
            if let Some(deadline) = self.deadline.take() {
                self.remaining = Some(deadline.saturating_duration_since(now));
            }
        } else if let Some(default_delay) = self.queue_item().map(duration) {
            if self.deadline.is_none() {
                let delay = self.remaining.take().unwrap_or(default_delay);
                self.deadline = Some(now + delay);
            }
            if self.deadline.is_some_and(|deadline| deadline <= now) {
                self.step_queue(true, now);
            }
        }
        self.grid_row = self.grid_row.min(self.grid_cell_count().saturating_sub(1));
    }

    fn is_active(&self, item: &PublishedSlot) -> bool {
        item.spec.mode != SlotMode::Exclusive
            || self
                .exclusive
                .get(&(item.spec.resolved_surface(), item.spec.group.clone()))
                == Some(&item.key)
    }

    pub fn on_surface(&self, surface: SlotSurface) -> impl Iterator<Item = &PublishedSlot> {
        self.surfaces
            .get(&surface)
            .into_iter()
            .flatten()
            .map(|&index| &self.items[index])
    }

    pub fn preemptive(&self) -> Option<&PublishedSlot> {
        self.on_surface(SlotSurface::NotchPopup).next()
    }

    pub fn queue_item(&self) -> Option<&PublishedSlot> {
        let key = self.selected.as_ref()?;
        self.items.iter().find(|item| {
            &item.key == key
                && item.spec.mode == SlotMode::Queued
                && item.spec.resolved_surface() == SlotSurface::NotchCompact
        })
    }

    pub fn ambient_reaction(&self) -> Option<lumi_sdk::slots::AmbientReaction> {
        self.items
            .iter()
            .filter(|item| item.spec.mode == SlotMode::Exclusive && self.is_active(item))
            .find_map(|item| item.reaction)
    }

    pub fn summary(&self) -> Option<&PublishedSlot> {
        self.queue_item().or_else(|| {
            self.on_surface(SlotSurface::NotchCompact)
                .find(|item| item.spec.mode == SlotMode::Exclusive)
        })
    }

    // 短时通知优先，结束后恢复最新进度。其他常驻槽位不触发紧凑岛。
    pub fn compact_item(&self) -> Option<&PublishedSlot> {
        self.compact_notice().or_else(|| {
            self.on_surface(SlotSurface::NotchCompact).find(|item| {
                item.key.plugin_id == "startup"
                    && item.key.address.slot_id == "boot_progress"
                    && matches!(item.content, lumi_sdk::slots::SlotContent::Progress { .. })
            })
        })
    }

    pub fn compact_notice(&self) -> Option<&PublishedSlot> {
        self.on_surface(SlotSurface::NotchPopup)
            .find(|item| item.expires.is_some())
    }

    pub(crate) fn overview_slot(&self, plugin: &str, slot: &str) -> Option<&PublishedSlot> {
        let matches_slot = |item: &&PublishedSlot| {
            item.key.plugin_id == plugin && item.key.address.slot_id == slot
        };
        self.queue_item()
            .filter(matches_slot)
            .or_else(|| self.items.iter().find(matches_slot))
    }

    pub fn step_queue(&mut self, forward: bool, now: Instant) -> bool {
        if self.preemptive().is_some() {
            return false;
        }
        let queue: Vec<_> = self
            .items
            .iter()
            .filter(|item| {
                item.spec.mode == SlotMode::Queued
                    && item.spec.resolved_surface() == SlotSurface::NotchCompact
            })
            .collect();
        if queue.is_empty() {
            return false;
        }
        let current = queue
            .iter()
            .position(|item| self.selected.as_ref() == Some(&item.key))
            .unwrap_or(0);
        let next = (current + if forward { 1 } else { queue.len() - 1 }) % queue.len();
        self.selected = Some(queue[next].key.clone());
        self.deadline = Some(now + duration(queue[next]));
        next != current
    }

    pub fn grid(&self) -> impl Iterator<Item = &PublishedSlot> {
        self.on_surface(SlotSurface::PanelTab)
            .filter(|item| item.spec.surface.is_none())
    }

    pub fn grid_row(&self) -> usize {
        self.grid_row
    }

    pub fn set_preview_empty_cells(&mut self, count: usize) {
        self.preview_empty_cells = count;
    }

    pub(crate) fn grid_cell_count(&self) -> usize {
        self.grid().count() + self.launcher_tabs + self.preview_empty_cells
    }

    pub fn scroll_grid(&mut self, forward: bool, columns: usize, visible_rows: usize) -> bool {
        let limit = self
            .grid_cell_count()
            .div_ceil(columns)
            .saturating_sub(visible_rows);
        let current = self.grid_row.min(limit);
        let row = if forward {
            current.saturating_add(1).min(limit)
        } else {
            current.saturating_sub(1)
        };
        let changed = current != row;
        self.grid_row = row;
        changed
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        let rotates = self
            .items
            .iter()
            .filter(|item| {
                item.spec.mode == SlotMode::Queued
                    && item.spec.resolved_surface() == SlotSurface::NotchCompact
            })
            .take(2)
            .count()
            == 2;
        self.items
            .iter()
            .filter_map(|item| item.expires)
            .chain(self.deadline.filter(|_| rotates))
            .min()
    }
}

fn duration(item: &PublishedSlot) -> Duration {
    Duration::from_millis(u64::from(
        item.spec.duration_ms.unwrap_or(3500).clamp(1000, 15_000),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_sdk::{
        SlotSpec,
        slots::{SlotAddress, SlotContent},
    };

    fn item(id: &str, mode: SlotMode, priority: i16, expires: Option<Instant>) -> PublishedSlot {
        PublishedSlot {
            key: SlotKey {
                plugin_id: "fixture".into(),
                generation: 1,
                address: SlotAddress {
                    slot_id: id.into(),
                    item_id: "item".into(),
                },
            },
            spec: SlotSpec {
                id: id.into(),
                mode,
                surface: None,
                tab_title: None,
                group: "group".into(),
                priority,
                template: "status".into(),
                duration_ms: Some(3000),
                ttl_ms: None,
                action: None,
                extra_actions: Vec::new(),
            },
            content: SlotContent::Status {
                title: id.into(),
                detail: String::new(),
            },
            expires,
            reaction: None,
        }
    }

    #[test]
    fn side_and_feed_items_keep_independent_keys_and_do_not_pause_compact_queue() {
        let now = Instant::now();
        let mut side = item("badge", SlotMode::Preemptive, 5, None);
        side.spec.surface = Some(SlotSurface::NotchSide);
        side.key.address.item_id = "wechat".into();
        let mut other = side.clone();
        other.key.address.item_id = "qq".into();
        let mut feed = item("recent", SlotMode::Grid, 5, None);
        feed.spec.surface = Some(SlotSurface::CompanionFeed);
        feed.key.address.item_id = "wechat-1024".into();
        let mut scheduler = SlotScheduler::default();
        scheduler.replace(
            vec![
                side,
                other,
                feed.clone(),
                item("queue", SlotMode::Queued, 0, None),
            ],
            now,
        );
        assert_eq!(scheduler.on_surface(SlotSurface::NotchSide).count(), 2);
        assert_eq!(
            scheduler
                .on_surface(SlotSurface::CompanionFeed)
                .next()
                .unwrap()
                .key,
            feed.key
        );
        assert!(scheduler.preemptive().is_none());
        assert_eq!(scheduler.summary().unwrap().spec.id, "queue");
        assert_eq!(scheduler.grid().count(), 0);
    }

    #[test]
    fn priority_and_ties_in_exclusive_group() {
        let now = Instant::now();
        let mut scheduler = SlotScheduler::default();
        let b = item("b", SlotMode::Exclusive, 5, None);
        let a = item("a", SlotMode::Exclusive, 5, None);
        let high = item(
            "high",
            SlotMode::Exclusive,
            9,
            Some(now + Duration::from_secs(1)),
        );
        scheduler.replace(vec![b.clone()], now);
        scheduler.replace(vec![a.clone(), b.clone()], now);
        assert_eq!(scheduler.summary().unwrap().spec.id, "b");
        scheduler.replace(vec![high, a, b], now);
        assert_eq!(scheduler.summary().unwrap().spec.id, "high");
        scheduler.tick(now + Duration::from_secs(1));
        assert_eq!(scheduler.summary().unwrap().spec.id, "a");
    }

    #[test]
    fn startup_progress_returns_after_notice_and_leaves_on_removal() {
        let now = Instant::now();
        let mut scheduler = SlotScheduler::default();
        let mut boot = item("boot_progress", SlotMode::Exclusive, 80, None);
        boot.key.plugin_id = "startup".into();
        boot.content = SlotContent::Progress {
            title: "序曲".into(),
            detail: String::new(),
            fraction: 0.5,
        };
        let notice = item("note", SlotMode::Preemptive, 2, Some(now + Duration::from_secs(1)));
        scheduler.replace(vec![boot, notice], now);
        assert_eq!(scheduler.compact_item().unwrap().spec.id, "note");
        scheduler.tick(now + Duration::from_secs(1));
        assert_eq!(scheduler.compact_item().unwrap().spec.id, "boot_progress");
        scheduler.replace(vec![], now + Duration::from_secs(2));
        assert!(scheduler.compact_item().is_none());
    }

    #[test]
    fn notice_pauses_rotation_and_manual_wheel_preserves_queue() {
        let now = Instant::now();
        let mut scheduler = SlotScheduler::default();
        let q1 = item("q1", SlotMode::Queued, 9, None);
        let q2 = item("q2", SlotMode::Queued, 5, None);
        scheduler.replace(vec![q2.clone(), q1.clone()], now);
        scheduler.tick(now + Duration::from_secs(1));
        let notice = item(
            "note",
            SlotMode::Preemptive,
            2,
            Some(now + Duration::from_secs(3)),
        );
        scheduler.replace(vec![notice, q2, q1], now + Duration::from_secs(1));
        assert_eq!(scheduler.compact_notice().unwrap().spec.id, "note");
        assert!(!scheduler.step_queue(true, now));
        scheduler.tick(now + Duration::from_secs(3));
        assert!(scheduler.compact_notice().is_none());
        assert_eq!(scheduler.summary().unwrap().spec.id, "q1");
        assert_eq!(
            scheduler.next_deadline(),
            Some(now + Duration::from_secs(5))
        );
        scheduler.tick(now + Duration::from_secs(5));
        assert_eq!(scheduler.summary().unwrap().spec.id, "q2");
        assert!(scheduler.step_queue(false, now + Duration::from_secs(6)));
        assert_eq!(scheduler.summary().unwrap().spec.id, "q1");
    }

    #[test]
    fn grid_scroll_bounds_follow_visible_columns_and_items() {
        let now = Instant::now();
        let mut scheduler = SlotScheduler::default();
        let items = (0..7)
            .map(|i| item(&format!("g{i}"), SlotMode::Grid, 0, None))
            .collect();
        scheduler.replace(items, now);
        assert_eq!(scheduler.grid().count(), 7);
        assert!(scheduler.scroll_grid(true, 2, 2));
        assert!(scheduler.scroll_grid(true, 2, 2));
        assert!(!scheduler.scroll_grid(true, 2, 2));
        assert_eq!(scheduler.grid_row(), 2);
        scheduler.replace(vec![item("new", SlotMode::Grid, 1, None)], now);
        assert_eq!(scheduler.grid_row(), 0);
    }
}
