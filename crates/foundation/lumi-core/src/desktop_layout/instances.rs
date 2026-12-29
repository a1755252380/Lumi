use super::{COUNT, Card, NAMES, Todo};
use crate::config::DesktopWidgets;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

/// 前九个索引保持原配置及 IPC 语义。副本只追加，隐藏时保留索引，避免旧布局指向另一份内容。
pub const CAPACITY: usize = COUNT + 18;
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Instance {
    pub kind: usize,
    pub enabled: bool,
    pub card: Card,
    pub clock_style: String,
    pub seconds: bool,
    pub date: bool,
    pub title: String,
    pub target: String,
    pub todos: Vec<Todo>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note_text: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placement {
    pub slot: usize,
    pub card: Card,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedLayout {
    pub name: String,
    pub display: String,
    pub items: Vec<Placement>,
}
impl DesktopWidgets {
    pub fn slot_count(&self) -> usize {
        (COUNT + self.instances.len()).min(CAPACITY)
    }
    pub fn kind(&self, i: usize) -> usize {
        if i < COUNT {
            return i;
        }
        self.instances
            .get(i - COUNT)
            .map_or(0, |x| x.kind.min(COUNT - 1))
    }
    pub fn slot_name(&self, i: usize) -> String {
        let name = NAMES[self.kind(i)];
        if i < COUNT {
            name.into()
        } else {
            format!("{name} · {}", i - COUNT + 1)
        }
    }
    pub fn card(&self, i: usize) -> &Card {
        if i < COUNT {
            &self.cards[i]
        } else {
            &self.instances[i - COUNT].card
        }
    }
    pub fn card_mut(&mut self, i: usize) -> &mut Card {
        if i < COUNT {
            &mut self.cards[i]
        } else {
            &mut self.instances[i - COUNT].card
        }
    }
    pub fn slots(&self) -> [bool; CAPACITY] {
        let mut flags = [false; CAPACITY];
        flags[..COUNT].copy_from_slice(&self.switches());
        for (flag, x) in flags[COUNT..].iter_mut().zip(&self.instances) {
            *flag = x.enabled && x.kind < COUNT
        }
        flags
    }
    pub fn shows(&self, kind: usize) -> bool {
        self.switches()[kind]
            || self
                .instances
                .iter()
                .take(CAPACITY - COUNT)
                .any(|x| x.enabled && x.kind == kind)
    }
    pub fn seconds_visible(&self) -> bool {
        (self.clock_enabled && self.clock_show_seconds)
            || self
                .instances
                .iter()
                .take(CAPACITY - COUNT)
                .any(|x| x.enabled && x.kind == 0 && x.seconds)
    }
    pub fn set_slot(&mut self, i: usize, on: bool) {
        if i < COUNT {
            self.toggle(i, on)
        } else {
            self.instances[i - COUNT].enabled = on
        }
    }
    /// 复用单卡渲染与编辑逻辑。投影只携带所选实例数据，不复制布局库和其他实例的待办。
    pub fn projected(&self, i: usize) -> Cow<'_, Self> {
        if i < COUNT || i >= self.slot_count() {
            return Cow::Borrowed(self);
        }
        let x = &self.instances[i - COUNT];
        let mut cfg = Self {
            material: self.material.clone(),
            theme_mode: self.theme_mode.clone(),
            ambient: self.ambient,
            adaptive_ink: self.adaptive_ink,
            clock_style: x.clock_style.clone(),
            clock_show_seconds: x.seconds,
            clock_show_date: x.date,
            clock_scale: x.card.scale,
            countdown_title: x.title.clone(),
            countdown_target_date: x.target.clone(),
            todos: x.todos.clone(),
            note_text: x.note_text.clone(),
            ..Default::default()
        };
        cfg.cards[self.kind(i)] = x.card.clone();
        Cow::Owned(cfg)
    }
    pub fn duplicate(&mut self, i: usize) -> Option<usize> {
        let index = self.slot_count();
        if index >= CAPACITY || i >= index {
            return None;
        }
        let kind = self.kind(i);
        let src = self.projected(i);
        let mut card = self.card(i).clone();
        card.locked = false;
        card.scale = (self.scale(i) * 100.).round() as u32;
        let pos = self.preferred(i);
        card.center = Some(pos.map(|v| {
            let n = (v * 10000.) as i32;
            if n > 6500 { n - 2300 } else { n + 2300 }
        }));
        let copy = Instance {
            kind,
            enabled: true,
            card,
            clock_style: src.clock_style.clone(),
            seconds: src.clock_show_seconds,
            date: src.clock_show_date,
            title: if kind == 3 {
                src.countdown_title.clone()
            } else {
                String::new()
            },
            target: if kind == 3 {
                src.countdown_target_date.clone()
            } else {
                String::new()
            },
            todos: if kind == 7 {
                src.todos.clone()
            } else {
                Vec::new()
            },
            note_text: if kind == super::NOTE_WIDGET_INDEX {
                src.note_text.clone()
            } else {
                String::new()
            },
        };
        self.instances.push(copy);
        Some(index)
    }
    pub fn set_content(&mut self, i: usize, src: &Self) {
        let x = &mut self.instances[i - COUNT];
        match x.kind {
            0 => {
                x.clock_style.clone_from(&src.clock_style);
                x.seconds = src.clock_show_seconds;
                x.date = src.clock_show_date;
            }
            3 => {
                x.title.clone_from(&src.countdown_title);
                x.target.clone_from(&src.countdown_target_date);
            }
            7 => x.todos.clone_from(&src.todos),
            super::NOTE_WIDGET_INDEX => x.note_text.clone_from(&src.note_text),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn widget_instances_roundtrip_and_hide_original() {
        let mut cfg: DesktopWidgets = toml::from_str("clock_enabled=true").unwrap();
        let legacy = toml::to_string(&cfg).unwrap();
        assert!(!legacy.contains("instances") && !legacy.contains("layouts"));
        let i = cfg.duplicate(0).unwrap();
        cfg.instances[0].seconds = true;
        cfg.clock_show_seconds = false;
        cfg.clock_enabled = false;
        assert!(cfg.shows(0) && cfg.seconds_visible());
        cfg.layouts.push(SavedLayout {
            name: "我的".into(),
            display: "A".into(),
            items: vec![Placement {
                slot: i,
                card: cfg.card(i).clone(),
            }],
        });
        cfg.adaptive_ink = true;
        let decoded: DesktopWidgets = toml::from_str(&toml::to_string(&cfg).unwrap()).unwrap();
        assert_eq!(decoded, cfg);
        assert!(decoded.projected(i).clock_show_seconds);

        // 复制实例支持独立的 size_class 与 style_variant，并在 projected(i) 中保持一致
        let mut sized = DesktopWidgets::default();
        sized.cards[0].size_class = Some(super::super::WidgetSizeClass::Wide);
        sized.cards[0].style_variant = Some("swiss_analog".into());
        let dup = sized.duplicate(0).unwrap();
        assert_eq!(sized.effective_size_class(dup), super::super::WidgetSizeClass::Wide);
        assert_eq!(sized.effective_style_variant(dup), "swiss_analog");
        assert_eq!(
            sized.projected(dup).effective_size_class(0),
            super::super::WidgetSizeClass::Wide
        );
        assert_eq!(sized.projected(dup).effective_style_variant(0), "swiss_analog");

        let areas = super::super::layout_slots(&cfg, [1200., 760.], &[], cfg.slots());
        assert!(areas[0].w == 0. && areas[i].w > 0.);

        // 单卡片静默环境态覆写：None 跟随全局、Some 覆盖、TOML 省略 None、副本保留覆写
        let mut amb_cfg = DesktopWidgets::default();
        assert!(!amb_cfg.effective_ambient(0));
        amb_cfg.ambient = true;
        assert!(amb_cfg.effective_ambient(0));
        amb_cfg.cards[0].ambient = Some(false);
        assert!(!amb_cfg.effective_ambient(0));
        assert!(amb_cfg.effective_ambient(1));
        amb_cfg.ambient = false;
        amb_cfg.cards[1].ambient = Some(true);
        assert!(amb_cfg.effective_ambient(1));
        let amb_toml = toml::to_string(&amb_cfg).unwrap();
        let amb_decoded: DesktopWidgets = toml::from_str(&amb_toml).unwrap();
        assert_eq!(amb_decoded.cards[0].ambient, Some(false));
        assert_eq!(amb_decoded.cards[1].ambient, Some(true));
        assert_eq!(amb_decoded.cards[2].ambient, None);
        let amb_dup = amb_cfg.duplicate(1).unwrap();
        assert!(amb_cfg.effective_ambient(amb_dup));
        assert!(amb_cfg.projected(amb_dup).effective_ambient(1));

        for k in 1..COUNT {
            cfg.duplicate(k).unwrap();
        }
        while cfg.duplicate(0).is_some() {}
        assert_eq!(cfg.slot_count(), CAPACITY);
    }
}
