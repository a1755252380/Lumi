//! 桌面层与编辑面板共用同一套 DIP 布局。避让结果仅用于显示，绝不写回用户坐标。
use crate::config::DesktopWidgets;
use serde::{Deserialize, Serialize};
use windows::{
    Win32::{
        Foundation::{BOOL, HANDLE, HWND, LPARAM, RECT},
        UI::WindowsAndMessaging::*,
    },
    core::w,
};

mod instances;
pub use instances::*;
pub const CORE_COUNT: usize = 10;
pub const COUNT: usize = 18;
pub const COMPANION_WIDGET_INDEX: usize = 8;
pub const LYRICS_WIDGET_INDEX: usize = 9;
pub const FOCUS_WIDGET_INDEX: usize = 10;
pub const NOTE_WIDGET_INDEX: usize = 11;
pub const PHOTO_WIDGET_INDEX: usize = 12;
pub const MIXER_WIDGET_INDEX: usize = 13;
pub const AIQUOTA_WIDGET_INDEX: usize = 14;
pub const PARCEL_WIDGET_INDEX: usize = 15;
pub const WATER_WIDGET_INDEX: usize = 16;
pub const MAIL_WIDGET_INDEX: usize = 17;

pub const NAMES: [&str; COUNT] = [
    "艺术时钟",
    "音乐唱片",
    "硬件监控",
    "倒数日",
    "极简日历",
    "天气预报",
    "外设电量",
    "待办事项",
    "陪伴聊天",
    "桌面歌词",
    "专注计时器",
    "桌面便签",
    "照片相框",
    "音量混音台",
    "AI 额度看板",
    "快递追踪",
    "饮水记录",
    "邮件摘要",
];

/// 桌面组件稳定类型枚举（与 `0..COUNT` 索引一一对应）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WidgetKind {
    Clock,
    Music,
    Hardware,
    Countdown,
    Calendar,
    Weather,
    Battery,
    Todo,
    Companion,
    Lyrics,
    Focus,
    Note,
    Photo,
    Mixer,
    Aiquota,
    Parcel,
    Water,
    Mail,
}

impl WidgetKind {
    pub const ALL: [Self; COUNT] = [
        Self::Clock,
        Self::Music,
        Self::Hardware,
        Self::Countdown,
        Self::Calendar,
        Self::Weather,
        Self::Battery,
        Self::Todo,
        Self::Companion,
        Self::Lyrics,
        Self::Focus,
        Self::Note,
        Self::Photo,
        Self::Mixer,
        Self::Aiquota,
        Self::Parcel,
        Self::Water,
        Self::Mail,
    ];

    pub const fn as_index(self) -> usize {
        self as usize
    }

    pub const fn from_index(index: usize) -> Option<Self> {
        if index < COUNT {
            Some(Self::ALL[index])
        } else {
            None
        }
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::Clock => "clock",
            Self::Music => "music",
            Self::Hardware => "hardware",
            Self::Countdown => "countdown",
            Self::Calendar => "calendar",
            Self::Weather => "weather",
            Self::Battery => "battery",
            Self::Todo => "todo",
            Self::Companion => "companion",
            Self::Lyrics => "lyrics",
            Self::Focus => "focus",
            Self::Note => "note",
            Self::Photo => "photo",
            Self::Mixer => "mixer",
            Self::Aiquota => "aiquota",
            Self::Parcel => "parcel",
            Self::Water => "water",
            Self::Mail => "mail",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key.trim().to_ascii_lowercase().as_str() {
            "clock" => Some(Self::Clock),
            "music" => Some(Self::Music),
            "hardware" => Some(Self::Hardware),
            "countdown" => Some(Self::Countdown),
            "calendar" => Some(Self::Calendar),
            "weather" => Some(Self::Weather),
            "battery" | "peripherals" => Some(Self::Battery),
            "todo" => Some(Self::Todo),
            "companion" | "chat" => Some(Self::Companion),
            "lyrics" => Some(Self::Lyrics),
            "focus" => Some(Self::Focus),
            "note" => Some(Self::Note),
            "photo" => Some(Self::Photo),
            "mixer" => Some(Self::Mixer),
            "aiquota" | "ai_quota" => Some(Self::Aiquota),
            "parcel" => Some(Self::Parcel),
            "water" => Some(Self::Water),
            "mail" => Some(Self::Mail),
            _ => None,
        }
    }

    pub const fn is_extended(self) -> bool {
        self.as_index() >= CORE_COUNT
    }
}

/// 兼容旧配置中 8 项或 10 项 cards 数组，自动用默认卡片补齐新增槽位。
pub fn deserialize_cards<'de, D>(deserializer: D) -> Result<[Card; COUNT], D::Error>
where
    D: serde::Deserializer<'de>,
{
    let items = Vec::<Card>::deserialize(deserializer)?;
    let mut cards: [Card; COUNT] = Default::default();
    for (slot, item) in cards.iter_mut().zip(items) {
        *slot = item;
    }
    Ok(cards)
}
pub const MATERIALS: [&str; 12] = [
    "follow",
    "liquid_glass",
    "acrylic",
    "glass",
    "liquid",
    "clear",
    "solid",
    "mica",
    "metal",
    "paper",
    "obsidian",
    "borderless",
];

/// 桌面组件标准响应式尺寸档位（与 `scale` 60..=180 连续缩放正交）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WidgetSizeClass {
    Small,
    Medium,
    Square,
    Wide,
    Banner,
}

impl WidgetSizeClass {
    pub const ALL: [Self; 5] = [
        Self::Small,
        Self::Medium,
        Self::Square,
        Self::Wide,
        Self::Banner,
    ];

    /// 标准 DIP 基准尺寸（100% 缩放下）。
    pub const fn base_dimensions(self) -> [f32; 2] {
        match self {
            Self::Small => [168.0, 168.0],
            Self::Medium => [352.0, 168.0],
            Self::Square => [352.0, 352.0],
            Self::Wide => [520.0, 216.0],
            Self::Banner => [312.0, 104.0],
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Medium => "medium",
            Self::Square => "square",
            Self::Wide => "wide",
            Self::Banner => "banner",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key.trim().to_ascii_lowercase().as_str() {
            "small" => Some(Self::Small),
            "medium" => Some(Self::Medium),
            "square" => Some(Self::Square),
            "wide" => Some(Self::Wide),
            "banner" => Some(Self::Banner),
            _ => None,
        }
    }
}

/// 各组件类型（`kind: 0..COUNT`）的默认尺寸档位。
pub const fn default_size_class(kind: usize) -> WidgetSizeClass {
    match kind {
        0 => WidgetSizeClass::Medium,
        1 => WidgetSizeClass::Medium,
        2 => WidgetSizeClass::Medium,
        3 => WidgetSizeClass::Medium,
        4 => WidgetSizeClass::Small,
        5 => WidgetSizeClass::Medium,
        6 => WidgetSizeClass::Medium,
        7 => WidgetSizeClass::Medium,
        8 => WidgetSizeClass::Small,
        9 => WidgetSizeClass::Medium,
        10 => WidgetSizeClass::Medium,
        11 => WidgetSizeClass::Small,
        12 => WidgetSizeClass::Small,
        13 => WidgetSizeClass::Medium,
        14 => WidgetSizeClass::Medium,
        15 => WidgetSizeClass::Medium,
        16 => WidgetSizeClass::Small,
        17 => WidgetSizeClass::Medium,
        _ => WidgetSizeClass::Medium,
    }
}

/// 各组件类型（`kind: 0..COUNT`）支持的尺寸档位列表。
pub const fn supported_size_classes(kind: usize) -> &'static [WidgetSizeClass] {
    use WidgetSizeClass::*;
    match kind {
        0 => &[Small, Medium, Wide, Banner],
        1 => &[Banner, Small, Medium, Square],
        2 => &[Small, Medium, Wide],
        3 => &[Small, Medium, Square],
        4 => &[Small, Square],
        5 => &[Small, Medium, Square],
        6 => &[Small, Medium],
        7 => &[Small, Medium, Square],
        8 => &[Small, Medium],
        9 => &[Small, Medium, Square, Wide, Banner],
        10 => &[Banner, Small, Medium],
        11 => &[Small, Medium, Square],
        12 => &[Small, Medium, Square],
        13 => &[Small, Medium],
        14 => &[Small, Medium, Square],
        15 => &[Small, Medium, Square],
        16 => &[Small, Medium],
        17 => &[Small, Medium],
        _ => &[Medium],
    }
}

/// 各组件类型（`kind: 0..COUNT`）的默认样式变体 ID。
pub const fn default_style_variant(kind: usize) -> &'static str {
    match kind {
        0 => "minimal_poster",
        1 => "frosted_album",
        2 => "sparkline",
        3 => "milestone",
        4 => "tear_page",
        5 => "solar_arc",
        6 => "device_rack",
        7 => "clean_list",
        8 => "persona_card",
        9 => "card",
        10 => "ring",
        11 => "paper",
        12 => "fullbleed",
        13 => "bars",
        14 => "default",
        15 => "default",
        16 => "default",
        17 => "default",
        _ => "default",
    }
}

/// 将已知样式变体 ID 规范化为渲染器可识别的稳定标识；未知样式安全回退到默认样式，绝不改写用户已保存字段。
pub fn resolve_known_style_variant(kind: usize, raw: &str) -> &'static str {
    let key = raw.trim();
    match (kind, key) {
        (0, "minimal_poster" | "minimal") => "minimal_poster",
        (0, "mechanical_flip" | "flip") => "mechanical_flip",
        (0, "swiss_analog" | "swiss") => "swiss_analog",
        (0, "editorial_serif" | "magazine") => "editorial_serif",
        (0, "digital") => "digital",
        (1, "vinyl") => "vinyl",
        (1, "frosted_album") => "frosted_album",
        (1, "lyric_focus") => "lyric_focus",
        (1, "disc") => "disc",
        (2, "sparkline") => "sparkline",
        (2, "precision_gauge" | "precision_gauges" | "gauge") => "precision_gauge",
        (3, "milestone") => "milestone",
        (3, "days_badge") => "days_badge",
        (3, "ticket_stamp") => "ticket_stamp",
        (4, "tear_page") => "tear_page",
        (4, "week_strip") => "week_strip",
        (4, "month_ring") => "month_ring",
        (5, "solar_arc") => "solar_arc",
        (5, "temp_badge") => "temp_badge",
        (5, "dual_metric") => "dual_metric",
        (5, "silhouette") => "silhouette",
        (6, "device_rack") => "device_rack",
        (6, "lowest_bar") => "lowest_bar",
        (6, "power_rings") => "power_rings",
        (7, "clean_list") => "clean_list",
        (7, "focus_first") => "focus_first",
        (7, "progress_ring") => "progress_ring",
        (8, "persona_card") => "persona_card",
        (9, "card" | "fluid") => "card",
        (9, "split") => "split",
        (9, "vinyl") => "vinyl",
        (9, "borderless") => "borderless",
        (9, "orbit" | "startrail") => "orbit",
        (9, "ticket") => "ticket",
        (9, "cassette") => "cassette",
        (10, "ring") => "ring",
        (10, "flip") => "flip",
        (11, "paper") => "paper",
        (11, "minimal") => "minimal",
        (12, "fullbleed") => "fullbleed",
        (12, "polaroid") => "polaroid",
        (13, "bars") => "bars",
        (14..=17, "default") => "default",
        _ => default_style_variant(kind),
    }
}

/// 将旧版 `clock_style` 字段平滑映射到新版样式变体与建议尺寸档位（仅在未显式指定时生效）。
pub fn map_legacy_clock_style(style: &str) -> (&str, Option<WidgetSizeClass>) {
    let trimmed = style.trim();
    if trimmed.is_empty() {
        return ("minimal_poster", None);
    }
    match trimmed {
        "modern" => ("minimal_poster", None),
        "serif" => ("editorial_serif", None),
        "flip_card" => ("mechanical_flip", None),
        "glass_pill" => ("minimal_poster", Some(WidgetSizeClass::Banner)),
        "minimal_typo" => ("minimal_poster", None),
        other => (other, None),
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Todo {
    /// 列表按只追加的组件槽位区分。旧数据首次关联时分配标识，改名或排序不改变身份。
    #[serde(skip_serializing_if = "String::is_empty")]
    pub id: String,
    pub text: String,
    pub done: bool,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CountdownItem {
    pub title: String,
    pub target_date: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Card {
    pub locked: bool,
    pub scale: u32,
    pub material: String,
    pub opacity: u32,
    /// 自定义中心点，单位为万分之一屏。未设置时兼容旧百分比坐标。
    pub center: Option<[i32; 2]>,
    pub hide_done: bool,
    /// 独立显示器设备名（如 `\\.\DISPLAY1`）。为 `None` 时跟随全局 `DesktopWidgets.monitor`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monitor: Option<String>,
    /// 卡片响应式尺寸档位（`small`/`medium`/`square`/`wide`/`banner`）。未设置时按组件默认档位或旧配置回退。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_class: Option<WidgetSizeClass>,
    /// 卡片样式变体标识（如 `minimal_poster`/`vinyl`/`sparkline`）。未设置时回退默认变体或旧 `clock_style`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style_variant: Option<String>,
    /// 单卡片独立玻璃感强度（0..=100，调控液态玻璃与亚克力的通透度与折射强度）。为 `None` 时跟随全局 `DesktopAesthetics.glass_blur_strength`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glass_intensity: Option<u32>,
    /// 单卡片外观明暗覆写：`None`/`Some("follow")` 跟随全局，`Some("light")` 白色，`Some("dark")` 暗色。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme_mode: Option<String>,
    /// 单卡片静默环境态覆写：`None` 跟随全局 `DesktopWidgets.ambient`，`Some(true)` 单独开启，`Some(false)` 单独关闭。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ambient: Option<bool>,
    /// 单卡片持续动效覆写：`None` 跟随全局 `DesktopWidgets.motion_enabled`（默认关闭）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion_enabled: Option<bool>,
}
impl Default for Card {
    fn default() -> Self {
        Self {
            locked: false,
            scale: 100,
            material: "follow".into(),
            opacity: 100,
            center: None,
            hide_done: false,
            monitor: None,
            size_class: None,
            style_variant: None,
            glass_intensity: None,
            theme_mode: None,
            ambient: None,
            motion_enabled: None,
        }
    }
}
impl DesktopWidgets {
    pub fn switches(&self) -> [bool; COUNT] {
        [
            self.clock_enabled,
            self.lyric_card_enabled,
            self.system_ring_enabled,
            self.countdown_enabled,
            self.calendar_enabled,
            self.weather_enabled,
            self.battery_enabled,
            self.todo_enabled,
            self.companion_enabled,
            self.lyrics_widget_enabled,
            self.focus_enabled,
            self.note_enabled,
            self.photo_enabled,
            self.mixer_enabled,
            self.aiquota_enabled,
            self.parcel_enabled,
            self.water_enabled,
            self.mail_enabled,
        ]
    }
    pub fn toggle(&mut self, i: usize, on: bool) {
        let field = match i {
            0 => &mut self.clock_enabled,
            1 => &mut self.lyric_card_enabled,
            2 => &mut self.system_ring_enabled,
            3 => &mut self.countdown_enabled,
            4 => &mut self.calendar_enabled,
            5 => &mut self.weather_enabled,
            6 => &mut self.battery_enabled,
            7 => &mut self.todo_enabled,
            8 => &mut self.companion_enabled,
            9 => &mut self.lyrics_widget_enabled,
            10 => &mut self.focus_enabled,
            11 => &mut self.note_enabled,
            12 => &mut self.photo_enabled,
            13 => &mut self.mixer_enabled,
            14 => &mut self.aiquota_enabled,
            15 => &mut self.parcel_enabled,
            16 => &mut self.water_enabled,
            17 => &mut self.mail_enabled,
            _ => return,
        };
        *field = on;
    }
    pub fn scale(&self, i: usize) -> f32 {
        (if i == 0 {
            self.clock_scale
        } else {
            self.card(i).scale
        })
        .clamp(60, 180) as f32
            / 100.
    }
    fn slot_clock_style(&self, i: usize) -> &str {
        if (COUNT..self.slot_count()).contains(&i) {
            self.instances[i - COUNT].clock_style.as_str()
        } else {
            self.clock_style.as_str()
        }
    }

    /// 返回槽位 `i` 实际生效的响应式尺寸档位（显式 `size_class` 优先，其次兼容旧 `clock_style = "glass_pill"`）。
    pub fn effective_size_class(&self, i: usize) -> WidgetSizeClass {
        let kind = self.kind(i);
        if i < self.slot_count()
            && let Some(sc) = self.card(i).size_class
        {
            return sc;
        }
        if kind == 0
            && let (_, Some(legacy_size)) = map_legacy_clock_style(self.slot_clock_style(i))
        {
            return legacy_size;
        }
        default_size_class(kind)
    }

    /// 返回槽位 `i` 实际生效的样式变体标识（显式 `style_variant` 优先，其次兼容旧 `clock_style` 与默认变体）。
    pub fn effective_style_variant(&self, i: usize) -> &str {
        let kind = self.kind(i);
        if i < self.slot_count()
            && let Some(v) = self
                .card(i)
                .style_variant
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            return v;
        }
        if kind == 0 {
            return map_legacy_clock_style(self.slot_clock_style(i)).0;
        }
        default_style_variant(kind)
    }

    pub fn base_size(&self, i: usize) -> [f32; 2] {
        self.effective_size_class(i).base_dimensions()
    }

    /// 返回槽位 `i` 实际生效的静默环境态（单卡片覆写优先，未设置时跟随全局 `self.ambient`）。
    pub fn effective_ambient(&self, i: usize) -> bool {
        (i < self.slot_count())
            .then(|| self.card(i).ambient)
            .flatten()
            .unwrap_or(self.ambient)
    }

    /// 返回槽位 `i` 当前是否允许持续动效：系统开启减少动画时强制返回 `false`，其余情况遵循单卡覆写→全局开关（默认关闭）。
    pub fn effective_motion_enabled(&self, i: usize, system_reduced_motion: bool) -> bool {
        if system_reduced_motion {
            return false;
        }
        (i < self.slot_count())
            .then(|| self.card(i).motion_enabled)
            .flatten()
            .unwrap_or(self.motion_enabled)
    }

    /// 返回槽位 `i` 强制明暗模式：`Some(true)` 强制白色，`Some(false)` 强制暗色，`None` 跟随系统/昼夜/壁纸自适应。
    pub fn resolved_theme_mode(&self, i: usize) -> Option<bool> {
        let card_mode = (i < self.slot_count())
            .then(|| self.card(i).theme_mode.as_deref())
            .flatten()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("follow"));
        let raw = card_mode.unwrap_or_else(|| self.theme_mode.trim());
        match raw.to_ascii_lowercase().as_str() {
            "light" => Some(true),
            "dark" => Some(false),
            _ => None,
        }
    }
    pub fn card_monitor_index(
        &self,
        i: usize,
        monitors: &[crate::display::Monitor],
    ) -> Option<usize> {
        if monitors.is_empty() {
            return None;
        }
        if let Some(name) = (i < self.slot_count())
            .then(|| self.card(i))
            .and_then(|c| c.monitor.as_deref())
        {
            if let Some(idx) = monitors.iter().position(|m| m.matches_name(name)) {
                return Some(idx);
            }
            // 目标显示器已断开时临时回退主屏，绝不改写已保存的 monitor 字段。
            return monitors.iter().position(|m| m.primary).or(Some(0));
        }
        let secondary = self.monitor.eq_ignore_ascii_case("secondary");
        monitors
            .iter()
            .position(|m| m.primary != secondary)
            .or_else(|| monitors.iter().position(|m| m.primary))
            .or(Some(0))
    }
    fn preferred(&self, i: usize) -> [f32; 2] {
        if let Some(xy) = self.card(i).center {
            return xy.map(|n| n.clamp(0, 10000) as f32 / 10000.);
        }
        match i {
            0 => [self.clock_x_pct, self.clock_y_pct],
            1 => [self.lyric_card_x_pct, self.lyric_card_y_pct],
            2 => [self.system_ring_x_pct, self.system_ring_y_pct],
            3 => [self.countdown_x_pct, self.countdown_y_pct],
            4 => [88, 17],
            5 => [12, 14],
            6 => [12, 48],
            7 => [88, 78],
            8 => [12, 82],
            9 => [50, 74],
            10 => [50, 44],
            11 => [24, 62],
            12 => [76, 44],
            13 => [30, 82],
            14 => [70, 82],
            15 => [76, 62],
            16 => [16, 30],
            _ => [84, 30],
        }
        .map(|n| n.min(100) as f32 / 100.)
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Area {
    pub fn overlap(self, r: Self) -> f32 {
        ((self.x + self.w).min(r.x + r.w) - self.x.max(r.x) + 10.).max(0.)
            * ((self.y + self.h).min(r.y + r.h) - self.y.max(r.y) + 10.).max(0.)
    }
    pub fn center(self, screen: [f32; 2]) -> [i32; 2] {
        [
            (self.x + self.w * 0.5) / screen[0],
            (self.y + self.h * 0.5) / screen[1],
        ]
        .map(|n| (n.clamp(0., 1.) * 10000.).round() as i32)
    }
}
/// 轻度边缘吸附：靠近屏幕四边舒适边距、屏幕中线或同屏其他组件边缘时吸附，超出阈值立即脱离。
pub const SNAP_THRESHOLD: f32 = 10.0;
pub const SNAP_EDGE_MARGIN: f32 = 12.0;

pub fn snap_area(candidate: Area, screen: [f32; 2], peers: &[Area], threshold: f32) -> Area {
    let min_x = 6.0;
    let max_x = (screen[0] - candidate.w - 6.0).max(min_x);
    let min_y = 6.0;
    let max_y = (screen[1] - candidate.h - 6.0).max(min_y);

    let mut x = candidate.x.clamp(min_x, max_x);
    let mut y = candidate.y.clamp(min_y, max_y);
    if threshold <= 0.0 {
        return Area { x, y, ..candidate };
    }

    let mut best_dx = threshold + 1.0;
    let mut snapped_x = x;
    let mut try_x = |target_x: f32| {
        let clamped = target_x.clamp(min_x, max_x);
        let d = (clamped - x).abs();
        if d <= threshold && d < best_dx {
            best_dx = d;
            snapped_x = clamped;
        }
    };
    try_x(SNAP_EDGE_MARGIN);
    try_x(screen[0] - SNAP_EDGE_MARGIN - candidate.w);
    try_x((screen[0] - candidate.w) * 0.5);
    for peer in peers {
        if peer.w <= 0.0 || peer.h <= 0.0 {
            continue;
        }
        try_x(peer.x);
        try_x(peer.x + peer.w - candidate.w);
        try_x(peer.x - candidate.w - SNAP_EDGE_MARGIN);
        try_x(peer.x + peer.w + SNAP_EDGE_MARGIN);
    }
    x = snapped_x;

    let mut best_dy = threshold + 1.0;
    let mut snapped_y = y;
    let mut try_y = |target_y: f32| {
        let clamped = target_y.clamp(min_y, max_y);
        let d = (clamped - y).abs();
        if d <= threshold && d < best_dy {
            best_dy = d;
            snapped_y = clamped;
        }
    };
    try_y(SNAP_EDGE_MARGIN);
    try_y(screen[1] - SNAP_EDGE_MARGIN - candidate.h);
    try_y((screen[1] - candidate.h) * 0.5);
    for peer in peers {
        if peer.w <= 0.0 || peer.h <= 0.0 {
            continue;
        }
        try_y(peer.y);
        try_y(peer.y + peer.h - candidate.h);
        try_y(peer.y - candidate.h - SNAP_EDGE_MARGIN);
        try_y(peer.y + peer.h + SNAP_EDGE_MARGIN);
    }
    y = snapped_y;

    Area { x, y, ..candidate }
}

/// 每次从期望坐标重新计算，不累计偏移。锁定项和用户放过的位置先占位。
pub fn layout(cfg: &DesktopWidgets, screen: [f32; 2], blocks: &[Area]) -> [Area; COUNT] {
    layout_subset(cfg, screen, blocks, cfg.switches())
}

/// 仅对 `mask[i] == true` 的卡片在当前显示器工作区内排版，用于多屏独立布局。
pub fn layout_subset(
    cfg: &DesktopWidgets,
    screen: [f32; 2],
    blocks: &[Area],
    mask: [bool; COUNT],
) -> [Area; COUNT] {
    layout_slots(cfg, screen, blocks, mask)
}
pub fn layout_slots<const N: usize>(
    cfg: &DesktopWidgets,
    screen: [f32; 2],
    blocks: &[Area],
    mut mask: [bool; N],
) -> [Area; N] {
    for flag in mask.iter_mut().skip(cfg.slot_count()) {
        *flag = false;
    }
    // 卡片变大后小屏可能排不开。仅在实际发生遮挡时等比收紧，换屏后恢复原尺寸。
    let mut result = place_cards(cfg, screen, blocks, 1., mask);
    // 显式放大的布局或用户已手动自由定位的布局优先保留用户设置的比例。
    if cfg.avoid
        && mask
            .iter()
            .enumerate()
            .all(|(i, &on)| !on || (cfg.scale(i) <= 1. && cfg.card(i).center.is_none()))
    {
        for fit in [0.94, 0.88, 0.82, 0.76, 0.70, 0.64] {
            if !result.iter().enumerate().any(|(i, a)| {
                a.w > 0.
                    && blocks
                        .iter()
                        .chain(&result[..i])
                        .any(|&b| b.w > 0. && a.overlap(b) > 0.)
            }) {
                break;
            }
            result = place_cards(cfg, screen, blocks, fit, mask);
        }
    }
    result
}
fn place_cards<const N: usize>(
    cfg: &DesktopWidgets,
    screen: [f32; 2],
    blocks: &[Area],
    fit: f32,
    mask: [bool; N],
) -> [Area; N] {
    let mut result = [Area::default(); N];
    let mut used = if cfg.avoid { blocks.to_vec() } else { vec![] };
    let mut ids: [usize; N] = std::array::from_fn(|i| i);
    ids.sort_by_key(|&i| {
        if !mask[i] {
            (true, true, 0)
        } else {
            let card = cfg.card(i);
            // 同优先级的手动卡片先放小卡，让展开后的大卡就近寻找空位。
            let area = if card.center.is_some() {
                let [w, h] = cfg.base_size(i);
                (w * h * cfg.scale(i).powi(2)) as u32
            } else {
                0
            };
            (!card.locked, card.center.is_none(), area)
        }
    });
    for i in ids {
        if !mask[i] {
            continue;
        }
        // 高 DPI 或切换到小屏时仅临时等比缩小，保留两侧边距和用户的期望尺寸。
        let [width, height] = cfg.base_size(i);
        let scale = (cfg.scale(i) * fit)
            .min((screen[0] - 12.).max(0.) / width)
            .min((screen[1] - 12.).max(0.) / height);
        let (w, h) = (width * scale, height * scale);
        let [px, py] = cfg.preferred(i);
        let limit = |n: f32, span: f32, len: f32| n.clamp(6., (span - len - 6.).max(6.));
        let x = limit(px * screen[0] - w / 2., screen[0], w);
        let y = limit(py * screen[1] - h / 2., screen[1], h);
        let mut best = Area { x, y, w, h };
        // 手动中心点也是期望位置，切换尺寸后按实际占用避让，缩回时可复位。
        let obstacles = &used;
        if cfg.avoid && obstacles.iter().any(|&r| best.overlap(r) > 0.) {
            let mut xs = vec![x];
            let mut ys = vec![y];
            for r in obstacles {
                xs.extend([r.x - w - 12., r.x + r.w + 12.]);
                ys.extend([r.y - h - 12., r.y + r.h + 12.]);
            }
            let mut score = (f32::INFINITY, f32::INFINITY, f32::INFINITY);
            for a in xs {
                for &b in &ys {
                    let r = Area {
                        x: limit(a, screen[0], w),
                        y: limit(b, screen[1], h),
                        w,
                        h,
                    };
                    let cost = (
                        // 空间不足时优先避开系统区域，再尽量减少组件间遮挡。
                        blocks.iter().map(|&q| r.overlap(q)).sum::<f32>(),
                        used[blocks.len()..]
                            .iter()
                            .map(|&q| r.overlap(q))
                            .sum::<f32>(),
                        (r.x - x).powi(2) + (r.y - y).powi(2),
                    );
                    if cost < score {
                        score = cost;
                        best = r;
                    }
                }
            }
        }
        result[i] = best;
        used.push(best);
    }
    result
}

// 窗口属性随 HWND 销毁自动清除，跨进程只传屏幕坐标，不交换配置或进程内指针。
const KEYS: [windows::core::PCWSTR; 4] = [
    w!("Lumi.Widget.Left"),
    w!("Lumi.Widget.Top"),
    w!("Lumi.Widget.Right"),
    w!("Lumi.Widget.Bottom"),
];
pub fn publish(hwnd: HWND, rect: RECT) {
    for (key, n) in KEYS
        .into_iter()
        .zip([rect.left, rect.top, rect.right, rect.bottom])
    {
        // SAFETY: 值仅作为有符号整数使用，偏置避开空句柄。
        unsafe {
            let _ = SetPropW(hwnd, key, HANDLE((n as isize + 1_000_000) as *mut _));
        }
    }
}
pub fn editing() -> bool {
    // SAFETY: 只检查独立编辑窗口是否可见，异常退出不遗留编辑标志。
    unsafe {
        FindWindowW(None, w!("Lumi · 桌面组件编辑")).is_ok_and(|h| IsWindowVisible(h).as_bool())
    }
}
pub fn obstacles(work: RECT, dpi: u32) -> Vec<Area> {
    unsafe extern "system" fn read(h: HWND, p: LPARAM) -> BOOL {
        // SAFETY: EnumWindows 同步调用；p 仅在本次枚举期间指向局部向量。
        unsafe {
            let out = &mut *(p.0 as *mut Vec<RECT>);
            if !IsWindowVisible(h).as_bool() {
                return BOOL(1);
            }
            let mut cls = [0u16; 64];
            let n = GetClassNameW(h, &mut cls);
            let class = String::from_utf16_lossy(&cls[..n as usize]);
            if matches!(class.as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
                let mut r = RECT::default();
                if GetWindowRect(h, &mut r).is_ok() {
                    out.push(r)
                }
            } else if matches!(class.as_str(), "Lumi.Overlay" | "Lumi.Visualizer") {
                let [left, top, right, bottom] =
                    KEYS.map(|k| (GetPropW(h, k).0 as isize).saturating_sub(1_000_000) as i32);
                if left < right
                    && top < bottom
                    && [left, top, right, bottom]
                        .iter()
                        .all(|n| n.unsigned_abs() < 500000)
                {
                    out.push(RECT {
                        left,
                        top,
                        right,
                        bottom,
                    })
                }
            }
            BOOL(1)
        }
    }
    let mut rects: Vec<RECT> = Vec::new();
    // SAFETY: 回调不保存传入的引用。
    unsafe {
        let _ = EnumWindows(Some(read), LPARAM((&mut rects as *mut Vec<RECT>) as isize));
    }
    let f = 96. / dpi.max(1) as f32;
    rects
        .into_iter()
        .filter(|r| {
            r.left < work.right && r.right > work.left && r.top < work.bottom && r.bottom > work.top
        })
        .take(24)
        .map(|r| Area {
            x: (r.left - work.left) as f32 * f,
            y: (r.top - work.top) as f32 * f,
            w: (r.right - r.left) as f32 * f,
            h: (r.bottom - r.top) as f32 * f,
        })
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn small_work_areas_fit_cards_without_changing_saved_geometry() {
        let mut cfg = DesktopWidgets {
            enabled: true,
            clock_show_seconds: true,
            ..Default::default()
        };
        for i in 0..COUNT {
            cfg.toggle(i, true);
            cfg.cards[i].center = Some([9500, 9500]);
        }
        for scale in [60, 100, 180] {
            cfg.clock_scale = scale;
            for card in &mut cfg.cards {
                card.scale = scale;
            }
            let large = layout(&cfg, [1920., 1080.], &[]);
            for dpi in [96., 120., 144., 192.] {
                let screen = [1366., 720.].map(|n| n * 96. / dpi);
                for (i, r) in layout(&cfg, screen, &[]).iter().enumerate() {
                    assert!(
                        r.x >= 6.
                            && r.y >= 6.
                            && r.x + r.w <= screen[0] - 5.99
                            && r.y + r.h <= screen[1] - 5.99,
                        "{i} {dpi} {r:?}"
                    );
                    let [w, h] = cfg.base_size(i);
                    assert!((r.w / w - r.h / h).abs() < 0.001);
                    assert_eq!(cfg.card(i).center, Some([9500, 9500]));
                    assert!((large[i].w - w * scale as f32 / 100.).abs() < 0.001);
                }
            }
            assert_eq!(large, layout(&cfg, [1920., 1080.], &[]));
        }
    }

    #[test]
    fn avoids_and_restores() {
        let mut c = DesktopWidgets::default();
        for i in 0..8 {
            c.toggle(i, true)
        }
        let b = [
            Area {
                x: 490.,
                y: 0.,
                w: 300.,
                h: 130.,
            },
            Area {
                x: 1190.,
                y: 200.,
                w: 90.,
                h: 460.,
            },
            Area {
                x: 0.,
                y: 690.,
                w: 1280.,
                h: 30.,
            },
        ];
        let screen = [1280., 720.];
        let initial = layout(&c, screen, &[]);
        let placed = layout(&c, screen, &b);
        for (i, r) in placed.iter().enumerate() {
            if r.w <= 0.0 || r.h <= 0.0 {
                continue;
            }
            for &a in b.iter().chain(&placed[..i]) {
                if a.w <= 0.0 || a.h <= 0.0 {
                    continue;
                }
                assert_eq!(r.overlap(a), 0., "{i} {r:?} {a:?}");
            }
        }
        assert_eq!(initial, layout(&c, screen, &[]));
    }
    #[test]
    fn manual_calendar_expands_below_devices_and_restores() {
        let mut cfg = DesktopWidgets {
            avoid: true,
            ..Default::default()
        };
        let screen = [1000., 1000.];
        let mut mask = [false; COUNT];
        mask[4] = true;
        mask[6] = true;
        cfg.cards[6].center = Some([2000, 900]);
        cfg.cards[6].size_class = Some(WidgetSizeClass::Medium);
        cfg.cards[4].center = Some([2000, 2700]);
        cfg.cards[4].size_class = Some(WidgetSizeClass::Small);
        let initial = layout_subset(&cfg, screen, &[], mask);
        cfg.cards[4].size_class = Some(WidgetSizeClass::Square);
        let expanded = layout_subset(&cfg, screen, &[], mask);
        assert_eq!(expanded[6], initial[6]);
        assert_eq!(expanded[4].y, expanded[6].y + expanded[6].h + 12.);
        assert_eq!(expanded[4].overlap(expanded[6]), 0.);
        cfg.cards[4].locked = true;
        let locked = layout_subset(&cfg, screen, &[], mask);
        assert_eq!(locked[4].overlap(locked[6]), 0.);
        cfg.avoid = false;
        let free = layout_subset(&cfg, screen, &[], mask);
        assert_eq!(locked[4], free[4]);
        assert!(free[4].overlap(free[6]) > 0.);
        cfg.avoid = true;
        cfg.cards[4].size_class = Some(WidgetSizeClass::Small);
        assert_eq!(initial, layout_subset(&cfg, screen, &[], mask));
    }

    #[test]
    fn manual_cards_avoid_system_surfaces_and_restore() {
        let mut cfg = DesktopWidgets {
            avoid: true,
            ..Default::default()
        };
        let screen = [1920., 1080.];
        for i in 0..COUNT {
            cfg.toggle(i, true);
            cfg.cards[i].center = Some([5000, 5000]);
        }
        let initial = layout(&cfg, screen, &[]);
        let dock = Area {
            x: 800.,
            y: 500.,
            w: 320.,
            h: 80.,
        };
        assert!(initial.iter().any(|a| a.overlap(dock) > 0.));
        for a in layout(&cfg, screen, &[dock]) {
            assert_eq!(a.overlap(dock), 0.);
        }
        assert_eq!(initial, layout(&cfg, screen, &[]));
        cfg.avoid = false;
        assert!(
            layout(&cfg, screen, &[dock])
                .iter()
                .all(|a| a.overlap(dock) > 0.)
        );
    }

    #[test]
    fn old_config_roundtrip() {
        let mut c: DesktopWidgets = toml::from_str("enabled=true\nclock_x_pct=13").unwrap();
        assert_eq!(c.clock_x_pct, 13);
        c.cards[1].center = Some([112, 4200]);
        c.todos.push(Todo {
            text: "验收".into(),
            done: true,
            ..Default::default()
        });
        assert_eq!(
            toml::from_str::<DesktopWidgets>(&toml::to_string(&c).unwrap()).unwrap(),
            c
        );

        // 旧配置文件中 cards 数组只有 8 项时，必须可平滑反序列化并默认关闭陪伴聊天卡片。
        let legacy_json = serde_json::json!({
            "enabled": true,
            "cards": vec![serde_json::json!({"scale": 115}); 8],
        });
        let upgraded: DesktopWidgets = serde_json::from_value(legacy_json).unwrap();
        assert_eq!(upgraded.cards.len(), COUNT);
        assert_eq!(upgraded.cards[0].scale, 115);
        assert_eq!(upgraded.cards[COMPANION_WIDGET_INDEX], Card::default());
        assert!(!upgraded.companion_enabled);

        // 旧配置文件中 cards 数组只有 9 项时，必须可平滑反序列化为 10 项并默认关闭独立桌面歌词组件。
        let legacy9_json = serde_json::json!({
            "enabled": true,
            "cards": vec![serde_json::json!({"scale": 108}); 9],
        });
        let upgraded9: DesktopWidgets = serde_json::from_value(legacy9_json).unwrap();
        assert_eq!(upgraded9.cards.len(), COUNT);
        assert_eq!(upgraded9.cards[LYRICS_WIDGET_INDEX], Card::default());
        assert!(!upgraded9.lyrics_widget_enabled);
        assert!(!upgraded9.lyrics_widget_show_controls);
    }

    #[test]
    fn snap_area_snaps_gently_to_edges_center_and_peers() {
        let screen = [1920., 1080.];
        // 靠近左边距 12px（在 10px 阈值内）
        let near_left = snap_area(
            Area {
                x: 18.,
                y: 200.,
                w: 300.,
                h: 160.,
            },
            screen,
            &[],
            SNAP_THRESHOLD,
        );
        assert_eq!(near_left.x, SNAP_EDGE_MARGIN);
        assert_eq!(near_left.y, 200.);

        // 超出阈值不吸附
        let free = snap_area(
            Area {
                x: 40.,
                y: 200.,
                w: 300.,
                h: 160.,
            },
            screen,
            &[],
            SNAP_THRESHOLD,
        );
        assert_eq!(free.x, 40.);

        // 靠近同屏另一卡片右侧 + 12px 间距
        let peer = Area {
            x: 100.,
            y: 120.,
            w: 200.,
            h: 160.,
        };
        let near_peer = snap_area(
            Area {
                x: 318.,
                y: 125.,
                w: 200.,
                h: 160.,
            },
            screen,
            &[peer],
            SNAP_THRESHOLD,
        );
        assert_eq!(near_peer.x, 312.);
        assert_eq!(near_peer.y, 120.);
    }

    #[test]
    fn size_class_dimensions_defaults_and_legacy_clock_compat() {
        assert_eq!(WidgetSizeClass::Small.base_dimensions(), [168., 168.]);
        assert_eq!(WidgetSizeClass::Medium.base_dimensions(), [352., 168.]);
        assert_eq!(WidgetSizeClass::Square.base_dimensions(), [352., 352.]);
        assert_eq!(WidgetSizeClass::Wide.base_dimensions(), [520., 216.]);
        assert_eq!(WidgetSizeClass::Banner.base_dimensions(), [312., 104.]);

        for kind in 0..COUNT {
            let def = default_size_class(kind);
            assert!(
                supported_size_classes(kind).contains(&def),
                "kind {kind} default {def:?} not in supported"
            );
        }

        let mut cfg = DesktopWidgets::default();
        for (legacy, expected_variant, expected_size) in [
            ("modern", "minimal_poster", WidgetSizeClass::Medium),
            ("serif", "editorial_serif", WidgetSizeClass::Medium),
            ("flip_card", "mechanical_flip", WidgetSizeClass::Medium),
            ("glass_pill", "minimal_poster", WidgetSizeClass::Banner),
            ("minimal_typo", "minimal_poster", WidgetSizeClass::Medium),
        ] {
            cfg.clock_style = legacy.into();
            assert_eq!(cfg.effective_style_variant(0), expected_variant);
            assert_eq!(cfg.effective_size_class(0), expected_size);
            assert_eq!(cfg.base_size(0), expected_size.base_dimensions());
        }

        // 显式 size_class 与 style_variant 优先于旧 clock_style
        cfg.clock_style = "glass_pill".into();
        cfg.cards[0].size_class = Some(WidgetSizeClass::Wide);
        cfg.cards[0].style_variant = Some("swiss_analog".into());
        assert_eq!(cfg.effective_size_class(0), WidgetSizeClass::Wide);
        assert_eq!(cfg.effective_style_variant(0), "swiss_analog");
        assert_eq!(cfg.base_size(0), [520., 216.]);

        // TOML 序列化：默认卡片不写入 size_class/style_variant；显式设置完整往返
        let plain = toml::to_string(&DesktopWidgets::default()).unwrap();
        assert!(!plain.contains("size_class") && !plain.contains("style_variant"));
        let serialized = toml::to_string(&cfg).unwrap();
        assert!(serialized.contains("size_class = \"wide\""));
        assert!(serialized.contains("style_variant = \"swiss_analog\""));
        let decoded: DesktopWidgets = toml::from_str(&serialized).unwrap();
        assert_eq!(decoded, cfg);
    }
}
