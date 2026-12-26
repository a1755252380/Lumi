use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    time::{Duration, Instant},
};

use lumi_core::event::ArtworkBitmap;
use lumi_sdk::{
    Manifest, SlotMode, SlotSurface, invalid,
    slots::{PublishedSlot, SlotAction, SlotAddress, SlotContent, SlotKey, SlotUpdate},
};

pub(crate) struct SlotHub {
    pub(crate) surfaces: crate::surface::Publisher,
    pub(crate) persona: crate::persona::Bindings,
    pub(crate) sidecar_anchor: Mutex<Option<lumi_sdk::rpc::SidecarAnchor>>,
    sessions: Mutex<BTreeMap<String, Source>>,
    order: Mutex<SlotOrder>,
    changed: Box<dyn Fn() -> bool + Send + Sync>,
    dirty: AtomicBool,
    next_feed_order: AtomicU64,
}

pub type SlotIcons = BTreeMap<SlotKey, Arc<ArtworkBitmap>>;

pub(crate) type SlotOrder = BTreeMap<String, Vec<String>>;

pub(crate) fn slot_group(mode: SlotMode) -> &'static str {
    match mode {
        SlotMode::Exclusive | SlotMode::Queued => "capsule",
        SlotMode::Grid => "grid",
        SlotMode::Preemptive => "notify",
    }
}

struct Source {
    generation: u64,
    items: BTreeMap<SlotAddress, PublishedSlot>,
    actions: SyncSender<SlotAction>,
    icons: BTreeMap<SlotAddress, Arc<ArtworkBitmap>>,
    feed_order: BTreeMap<SlotAddress, u64>,
    notices: BTreeMap<String, Instant>,
}

impl SlotHub {
    pub fn new(changed: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        Self {
            sessions: Default::default(),
            surfaces: Default::default(),
            persona: Default::default(),
            sidecar_anchor: Mutex::new(None),
            order: Default::default(),
            changed: Box::new(changed),
            dirty: AtomicBool::new(false),
            next_feed_order: AtomicU64::new(1),
        }
    }

    pub(crate) fn wake(&self) {
        if !self.dirty.swap(true, Ordering::AcqRel) && !(self.changed)() {
            self.dirty.store(false, Ordering::Release);
        }
    }

    /// 检查是否存在尚未被主循环消费的插槽变更，用于在 Win32 模态循环吞掉线程消息后自愈。
    pub(crate) fn is_dirty(&self) -> bool {
        self.dirty.load(Ordering::Acquire)
    }

    /// 强制移除指定插件的插槽会话；若存在残留项则触发宿主刷新。
    pub(crate) fn remove_plugin(&self, id: &str) {
        let changed = {
            let mut sessions = self.sessions.lock().unwrap();
            sessions.remove(id).is_some_and(|s| !s.items.is_empty())
        };
        if changed {
            self.wake();
        }
    }

    pub fn open(
        self: &Arc<Self>,
        manifest: &Manifest,
        generation: u64,
        package_dir: &Path,
    ) -> SlotSession {
        let id = manifest.id.clone();
        let (actions, incoming) = mpsc::sync_channel(8);
        self.sessions.lock().unwrap().insert(
            id.clone(),
            Source {
                generation,
                items: BTreeMap::new(),
                actions,
                icons: BTreeMap::new(),
                feed_order: BTreeMap::new(),
                notices: BTreeMap::new(),
            },
        );
        SlotSession {
            hub: Arc::clone(self),
            id,
            generation,
            incoming,
            assets: package_dir
                .canonicalize()
                .ok()
                .map(|root| root.join("assets")),
        }
    }

    pub fn snapshot(&self) -> Vec<PublishedSlot> {
        self.collect_slots(true, false).0
    }

    pub fn snapshot_with_icons(&self) -> (Vec<PublishedSlot>, SlotIcons) {
        self.collect_slots(true, true)
    }

    pub(crate) fn preview_snapshot(&self) -> Vec<PublishedSlot> {
        self.collect_slots(false, false).0
    }

    fn collect_slots(
        &self,
        consume_notification: bool,
        include_icons: bool,
    ) -> (Vec<PublishedSlot>, SlotIcons) {
        let now = Instant::now();
        let sessions = self.sessions.lock().unwrap();
        let order = self.order.lock().unwrap();
        if consume_notification {
            self.dirty.store(false, Ordering::Release);
        }
        let mut icons = BTreeMap::new();
        let mut items: Vec<_> = sessions
            .values()
            .flat_map(|source| {
                source
                    .items
                    .values()
                    .filter(move |item| item.expires.is_none_or(|until| until > now))
                    .map(move |item| (source, item))
            })
            .map(|(source, item)| {
                if include_icons && let Some(icon) = source.icons.get(&item.key.address) {
                    icons.insert(item.key.clone(), Arc::clone(icon));
                }
                (
                    item.clone(),
                    source
                        .feed_order
                        .get(&item.key.address)
                        .copied()
                        .unwrap_or(0),
                )
            })
            .map(|(mut item, feed_order)| {
                if let Some(rank) = order
                    .get(slot_group(item.spec.mode))
                    .and_then(|ids| ids.iter().position(|id| id == &item.key.plugin_id))
                {
                    item.spec.priority = i16::MAX - rank.min(255) as i16;
                }
                (item, feed_order)
            })
            .collect();
        items.sort_by_key(|(_, order)| std::cmp::Reverse(*order));
        (items.into_iter().map(|(item, _)| item).collect(), icons)
    }

    pub(crate) fn set_order(&self, order: SlotOrder) {
        *self.order.lock().unwrap() = order;
        self.wake();
    }

    pub fn action(&self, key: &SlotKey, extra: Option<&str>) -> bool {
        let sessions = self.sessions.lock().unwrap();
        let Some(source) = sessions
            .get(&key.plugin_id)
            .filter(|s| s.generation == key.generation)
        else {
            return false;
        };
        let Some(item) = source
            .items
            .get(&key.address)
            .filter(|item| item.expires.is_none_or(|until| until > Instant::now()))
        else {
            return false;
        };
        let chosen = match extra {
            Some(id) => item
                .spec
                .extra_actions
                .iter()
                .find(|action| action.id == id)
                .map(|action| &action.id),
            None => item.spec.action.as_ref(),
        };
        let sent = chosen.is_some_and(|action| {
            source
                .actions
                .try_send(SlotAction {
                    address: key.address.clone(),
                    action: action.clone(),
                })
                .is_ok()
        });
        #[cfg(windows)]
        if sent {
            // 将用户点击灵动岛卡片获得的前台许可交接给插件进程，减少置前被拦截。
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(
                    windows::Win32::UI::WindowsAndMessaging::ASFW_ANY,
                );
            }
        }
        sent
    }
}

pub(crate) struct SlotSession {
    hub: Arc<SlotHub>,
    id: String,
    generation: u64,
    incoming: Receiver<SlotAction>,
    assets: Option<PathBuf>,
}

impl SlotSession {
    pub fn upsert(&self, manifest: &Manifest, update: SlotUpdate) -> io::Result<()> {
        if !update.address.valid() {
            return Err(invalid("invalid slot address"));
        }
        let mut spec = manifest
            .slots
            .iter()
            .find(|slot| slot.id == update.address.slot_id)
            .ok_or_else(|| invalid("slot is not declared by the manifest"))?
            .clone();
        update.content.validate(&spec.template)?;
        if update.reaction.is_some()
            && (!matches!(spec.mode, SlotMode::Exclusive)
                || !manifest
                    .capabilities
                    .iter()
                    .any(|capability| capability == "ambient-reaction"))
        {
            return Err(invalid("ambient reaction capability is not declared"));
        }
        // 资源读取和图片解码在插件会话线程执行，不持有宿主插槽锁。
        let icon = match &update.content {
            SlotContent::Badge(badge) => Some(&badge.icon),
            SlotContent::FeedItem(item) => Some(&item.icon),
            SlotContent::Ring(item) => item.icon.as_ref(),
            _ => None,
        }
        .and_then(|icon| crate::slot_icons::load(self.assets.as_deref()?, icon));
        spec.priority = spec.priority.clamp(-100, 100);
        let now = Instant::now();
        let mut sessions = self.hub.sessions.lock().unwrap();
        let source = sessions
            .get_mut(&self.id)
            .filter(|s| s.generation == self.generation)
            .ok_or_else(|| invalid("slot session is closed"))?;
        source
            .items
            .retain(|_, item| item.expires.is_none_or(|until| until > now));
        if source.items.len() >= 32 && !source.items.contains_key(&update.address) {
            return Err(invalid("slot item limit reached"));
        }
        let expires = if spec.resolved_surface() == SlotSurface::NotchPopup {
            let ttl = spec.ttl_ms.unwrap_or(2400).min(3000);
            let previous = source
                .items
                .get(&update.address)
                .and_then(|item| item.expires);
            if previous.is_none() {
                if source
                    .notices
                    .get(&spec.id)
                    .is_some_and(|last| now.duration_since(*last) < Duration::from_secs(5))
                {
                    return Err(invalid("notice slot is cooling down"));
                }
                source.notices.insert(spec.id.clone(), now);
            }
            previous.or_else(|| Some(now + Duration::from_millis(u64::from(ttl))))
        } else {
            spec.ttl_ms
                .map(|ms| now + Duration::from_millis(u64::from(ms.min(86_400_000))))
        };
        source
            .icons
            .retain(|address, _| source.items.contains_key(address));
        source
            .feed_order
            .retain(|address, _| source.items.contains_key(address));
        if spec.resolved_surface() == SlotSurface::CompanionFeed {
            source
                .feed_order
                .entry(update.address.clone())
                .or_insert_with(|| self.hub.next_feed_order.fetch_add(1, Ordering::Relaxed));
        }
        source.icons.remove(&update.address);
        if let Some(icon) = icon {
            source.icons.insert(update.address.clone(), icon);
        }
        source.items.insert(
            update.address.clone(),
            PublishedSlot {
                key: SlotKey {
                    plugin_id: self.id.clone(),
                    generation: self.generation,
                    address: update.address,
                },
                spec,
                content: update.content,
                expires,
                reaction: update.reaction,
            },
        );
        drop(sessions);
        self.hub.wake();
        Ok(())
    }

    pub fn remove(&self, address: SlotAddress) -> io::Result<()> {
        if !address.valid() {
            return Err(invalid("invalid slot address"));
        }
        let removed = self
            .hub
            .sessions
            .lock()
            .unwrap()
            .get_mut(&self.id)
            .filter(|s| s.generation == self.generation)
            .and_then(|s| {
                s.icons.remove(&address);
                s.feed_order.remove(&address);
                s.items.remove(&address)
            })
            .is_some();
        if removed {
            self.hub.wake();
        }
        Ok(())
    }

    pub fn next_action(&self) -> Option<SlotAction> {
        self.incoming.try_iter().find(|action| {
            self.hub
                .sessions
                .lock()
                .unwrap()
                .get(&self.id)
                .filter(|source| source.generation == self.generation)
                .and_then(|source| source.items.get(&action.address))
                .is_some_and(|item| item.expires.is_none_or(|until| until > Instant::now()))
        })
    }
}

impl Drop for SlotSession {
    fn drop(&mut self) {
        let mut sessions = self.hub.sessions.lock().unwrap();
        if sessions
            .get(&self.id)
            .is_some_and(|source| source.generation == self.generation)
        {
            let changed = sessions
                .remove(&self.id)
                .is_some_and(|s| !s.items.is_empty());
            drop(sessions);
            if changed {
                self.hub.wake();
            }
        }
    }
}

#[cfg(test)]
mod surface_tests {
    use super::*;
    use lumi_sdk::slots::{BadgeContent, FeedItemContent, IconRef};

    #[test]
    fn side_badges_are_persistent_and_actions_preserve_the_whole_address() {
        let manifest: Manifest = serde_json::from_value(serde_json::json!({
            "manifest_version": 1, "id": "fixture", "name": "Fixture", "version": "1.0.0", "kind": "data",
            "protocol": {"min": 1, "max": 1}, "entry": "plugin-fixture.exe",
            "capabilities": ["surface-notch-side"],
            "slots": [
                {"id": "badge", "mode": "preemptive", "surface": "notch_side", "group": "notify", "template": "badge", "action": "open"},
                {"id": "recent", "mode": "grid", "surface": "companion_feed", "group": "notify", "template": "feed_item", "action": "open"}
            ]
        })).unwrap();
        manifest.validate().unwrap();
        let hub = Arc::new(SlotHub::new(|| true));
        let package = tempfile::tempdir().unwrap();
        let session = hub.open(&manifest, 7, package.path());
        for id in ["wechat", "qq"] {
            let badge = BadgeContent {
                icon: IconRef::Builtin(id.into()),
                label: id.into(),
                unread: 1,
                pulse: true,
                accent: None,
            };
            session
                .upsert(
                    &manifest,
                    lumi_sdk::data_plugin::card("badge", id, SlotContent::Badge(badge)),
                )
                .unwrap();
        }
        let feed = FeedItemContent {
            icon: IconRef::Builtin("wechat".into()),
            title: "微信".into(),
            detail: String::new(),
            time_text: String::new(),
            unread: 1,
            accent: None,
        };
        session
            .upsert(
                &manifest,
                lumi_sdk::data_plugin::card("recent", "wechat-1024", SlotContent::FeedItem(feed)),
            )
            .unwrap();
        let items = hub.snapshot();
        assert_eq!(items.len(), 3);
        for item in items {
            assert_eq!(item.expires, None);
            let mut stale = item.key.clone();
            stale.generation -= 1;
            assert!(!hub.action(&stale, None));
            assert!(hub.action(&item.key, None));
            assert_eq!(session.next_action().unwrap().address, item.key.address);
        }
    }

    #[test]
    fn dirty_flag_tracks_pending_updates_and_plugin_removal_clears_slots() {
        let manifest: Manifest = serde_json::from_value(serde_json::json!({
            "manifest_version": 1, "id": "salary", "name": "Salary", "version": "1.0.0", "kind": "data",
            "protocol": {"min": 1, "max": 1}, "entry": "plugin-salary.exe",
            "slots": [
                {"id": "summary", "mode": "grid", "group": "salary", "template": "salary"}
            ]
        })).unwrap();
        manifest.validate().unwrap();
        let hub = Arc::new(SlotHub::new(|| true));
        let package = tempfile::tempdir().unwrap();
        let session = hub.open(&manifest, 1, package.path());
        assert!(!hub.is_dirty());
        session
            .upsert(
                &manifest,
                lumi_sdk::data_plugin::card(
                    "summary",
                    "salary",
                    SlotContent::Salary(lumi_sdk::slots::SalarySnapshot {
                        amount: 100.0,
                        rate: 0.01,
                        progress: 0.5,
                        status: "距下班 02:00".into(),
                        per_minute: false,
                        show_compact: false,
                        config_revision: 1,
                    }),
                ),
            )
            .unwrap();
        // 模拟 Win32 模态循环吞掉唤醒消息后，dirty 依然保持置位，主循环可据此补偿刷新。
        assert!(hub.is_dirty());
        assert_eq!(hub.snapshot().len(), 1);
        assert!(!hub.is_dirty());
        hub.remove_plugin("salary");
        assert!(hub.is_dirty());
        assert!(hub.snapshot().is_empty());
        assert!(!hub.is_dirty());
        drop(session);
    }
}
