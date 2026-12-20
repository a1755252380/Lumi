use crate::{SlotSpec, invalid, valid_id};
use serde::{Deserialize, Serialize};
use std::{io, time::Instant};

pub const SLOT_UPSERT: &str = "slot.upsert";
pub const SLOT_REMOVE: &str = "slot.remove";
pub const ACTION_INVOKE: &str = "action.invoke";

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SlotAddress {
    pub slot_id: String,
    pub item_id: String,
}

impl SlotAddress {
    pub fn valid(&self) -> bool {
        valid_id(&self.slot_id) && valid_id(&self.item_id)
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize, Serialize)]
pub struct SlotKey {
    pub plugin_id: String,
    pub generation: u64,
    pub address: SlotAddress,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(tag = "template", rename_all = "snake_case", deny_unknown_fields)]
pub enum SlotContent {
    Status {
        title: String,
        detail: String,
    },
    Progress {
        title: String,
        detail: String,
        fraction: f32,
    },
    List {
        title: String,
        items: Vec<String>,
    },
    Notice {
        title: String,
        detail: String,
    },
    Salary(SalarySnapshot),
    Badge(BadgeContent),
    FeedItem(FeedItemContent),
    Metric(MetricContent),
    Ring(RingContent),
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IconRef {
    Builtin(String),
    /// 路径相对于插件包内的 assets 目录，统一使用正斜杠。
    Asset(String),
}

impl IconRef {
    pub fn validate(&self) -> io::Result<()> {
        let valid = match self {
            Self::Builtin(id) => crate::valid_id(id),
            Self::Asset(path) => {
                path.len() <= 240
                    && path.split('/').all(|part| {
                        !part.is_empty()
                            && !part.ends_with(['.', ' '])
                            && !part
                                .chars()
                                .any(|ch| ch.is_control() || r#"\:<>"|?*"#.contains(ch))
                    })
            }
        };
        valid
            .then_some(())
            .ok_or_else(|| invalid("invalid slot icon reference"))
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BadgeContent {
    pub icon: IconRef,
    pub label: String,
    pub unread: u32,
    pub pulse: bool,
    pub accent: Option<[u8; 3]>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FeedItemContent {
    pub icon: IconRef,
    pub title: String,
    pub detail: String,
    pub time_text: String,
    pub unread: u32,
    pub accent: Option<[u8; 3]>,
}

/// 带单位的数值，可附带变化速率与进度。
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MetricContent {
    pub title: String,
    pub detail: String,
    pub value: f64,
    pub unit: String,
    pub rate: Option<MetricRate>,
    pub progress: Option<f32>,
    #[serde(default)]
    pub show_compact: bool,
    #[serde(default)]
    pub revision: u64,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MetricRate {
    pub value: f64,
    pub interval_seconds: u32,
}

/// 环形百分比使用 0 到 1 的归一值，配色与图标由发布方选择。
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RingContent {
    pub title: String,
    pub detail: String,
    pub fraction: f32,
    pub icon: Option<IconRef>,
    pub accent: Option<[u8; 3]>,
}

/// Calculated by the salary plugin and rendered by the companion panel.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SalarySnapshot {
    pub amount: f64,
    pub rate: f64,
    pub progress: f32,
    pub status: String,
    pub per_minute: bool,
    pub show_compact: bool,
    pub config_revision: u64,
}

impl SlotContent {
    pub fn title(&self) -> &str {
        match self {
            Self::Status { title, .. }
            | Self::Progress { title, .. }
            | Self::List { title, .. }
            | Self::Notice { title, .. } => title,
            Self::Salary(_) => "碎银几两",
            Self::Badge(badge) => &badge.label,
            Self::FeedItem(item) => &item.title,
            Self::Metric(item) => &item.title,
            Self::Ring(item) => &item.title,
        }
    }

    pub fn detail(&self) -> &str {
        match self {
            Self::Status { detail, .. }
            | Self::Progress { detail, .. }
            | Self::Notice { detail, .. } => detail,
            Self::List { items, .. } => items.first().map_or("", String::as_str),
            Self::Salary(snapshot) => &snapshot.status,
            Self::Badge(_) => "",
            Self::FeedItem(item) => &item.detail,
            Self::Metric(item) => &item.detail,
            Self::Ring(item) => &item.detail,
        }
    }

    pub fn validate(&self, template: &str) -> io::Result<()> {
        let text = |value: &str, length| {
            value.chars().count() <= length && !value.chars().any(char::is_control)
        };
        let valid = match self {
            Self::Status { detail, .. } => template == "status" && text(detail, 192),
            Self::Progress {
                detail, fraction, ..
            } => template == "progress" && text(detail, 192) && (0.0..=1.0).contains(fraction),
            Self::List { items, .. } => {
                template == "list" && items.len() <= 4 && items.iter().all(|item| text(item, 96))
            }
            Self::Notice { detail, .. } => template == "notice" && text(detail, 192),
            Self::Badge(badge) => template == "badge" && badge.icon.validate().is_ok(),
            Self::FeedItem(item) => {
                template == "feed_item"
                    && item.icon.validate().is_ok()
                    && text(&item.detail, 128)
                    && text(&item.time_text, 16)
            }
            Self::Metric(item) => {
                template == "metric"
                    && text(&item.detail, 128)
                    && text(&item.unit, 16)
                    && item.value.is_finite()
                    && item
                        .rate
                        .as_ref()
                        .is_none_or(|rate| rate.value.is_finite() && rate.interval_seconds > 0)
                    && item
                        .progress
                        .is_none_or(|fraction| (0.0..=1.0).contains(&fraction))
            }
            Self::Ring(item) => {
                template == "ring"
                    && text(&item.detail, 128)
                    && (0.0..=1.0).contains(&item.fraction)
                    && item
                        .icon
                        .as_ref()
                        .is_none_or(|icon| icon.validate().is_ok())
            }
            Self::Salary(snapshot) => {
                template == "salary"
                    && (0.0..=100_000_000.0).contains(&snapshot.amount)
                    && (0.0..=100_000_000.0).contains(&snapshot.rate)
                    && (0.0..=1.0).contains(&snapshot.progress)
                    && text(&snapshot.status, 96)
            }
        };
        if valid && !self.title().trim().is_empty() && text(self.title(), 64) {
            Ok(())
        } else {
            Err(invalid("invalid slot template or content"))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AmbientReaction {
    Thunder,
    Snow,
    Hot,
    Cold,
    Rainy,
    Night,
    Sunny,
    /// 摸鱼搭子等守护插件联动表情（支持灵动岛收起态即时变脸）
    Watching,
    Slacking,
    Wary,
    Boss,
    Working,
    Relieved,
    Sleepy,
}

impl AmbientReaction {
    /// 守护/状态提示类表情允许在灵动岛收起态也即时触发小机器人反应。
    pub fn allows_compact_reaction(self) -> bool {
        matches!(
            self,
            Self::Watching
                | Self::Slacking
                | Self::Wary
                | Self::Boss
                | Self::Working
                | Self::Relieved
                | Self::Sleepy
        )
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SlotUpdate {
    pub address: SlotAddress,
    pub content: SlotContent,
    pub reaction: Option<AmbientReaction>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SlotAction {
    pub address: SlotAddress,
    pub action: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct PublishedSlot {
    pub key: SlotKey,
    pub spec: SlotSpec,
    pub content: SlotContent,
    #[serde(skip)]
    pub expires: Option<Instant>,
    pub reaction: Option<AmbientReaction>,
}

#[derive(Deserialize, Serialize)]
pub struct SlotDeclaration {
    pub plugin_id: String,
    pub plugin_name: String,
    pub spec: SlotSpec,
}

#[derive(Deserialize, Serialize)]
pub struct SlotPreviewSnapshot {
    pub declarations: Vec<SlotDeclaration>,
    pub items: Vec<(PublishedSlot, Option<u64>)>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_assets_are_package_relative_on_windows() {
        for path in [
            "../icon.png",
            "nested/../icon.png",
            "/icon.png",
            r"C:\icon.png",
            "C:/icon.png",
            r"nested\icon.png",
            "icon.png:stream",
            "folder/.. /icon.png",
        ] {
            assert!(IconRef::Asset(path.into()).validate().is_err(), "{path}");
        }
        assert!(IconRef::Asset("icons/wechat.png".into()).validate().is_ok());
    }

    #[test]
    fn generic_metric_and_ring_validate_numeric_ranges() {
        let metric = MetricContent {
            title: "Metric".into(),
            detail: "Working".into(),
            value: 20.0,
            unit: "元".into(),
            rate: Some(MetricRate {
                value: 1.0,
                interval_seconds: 60,
            }),
            progress: Some(0.4),
            show_compact: true,
            revision: 2,
        };
        let content = SlotContent::Metric(metric.clone());
        let wire = serde_json::to_value(&content).unwrap();
        assert_eq!(wire["template"], "metric");
        assert_eq!(
            serde_json::from_value::<SlotContent>(wire).unwrap(),
            content
        );
        assert!(content.validate("metric").is_ok());
        assert!(
            SlotContent::Metric(MetricContent {
                value: f64::INFINITY,
                ..metric
            })
            .validate("metric")
            .is_err()
        );
        let ring = RingContent {
            title: "AI".into(),
            detail: "50%".into(),
            fraction: 0.5,
            icon: Some(IconRef::Builtin("sparkle".into())),
            accent: None,
        };
        assert!(SlotContent::Ring(ring.clone()).validate("ring").is_ok());
        assert!(
            SlotContent::Ring(RingContent {
                fraction: 1.1,
                ..ring
            })
            .validate("ring")
            .is_err()
        );
    }

    #[test]
    fn feed_wire_format_enforces_character_limits() {
        let mut feed = FeedItemContent {
            icon: IconRef::Builtin("mail".into()),
            title: "信".repeat(64),
            detail: "件".repeat(128),
            time_text: "0".repeat(16),
            unread: 1,
            accent: Some([1, 2, 3]),
        };
        let content = SlotContent::FeedItem(feed.clone());
        let wire = serde_json::to_value(&content).unwrap();
        assert_eq!(wire["template"], "feed_item");
        assert_eq!(
            serde_json::from_value::<SlotContent>(wire).unwrap(),
            content
        );
        assert!(content.validate("feed_item").is_ok());
        feed.detail.push('件');
        assert!(SlotContent::FeedItem(feed).validate("feed_item").is_err());
    }
}
