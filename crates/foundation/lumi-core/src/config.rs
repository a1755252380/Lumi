use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    error::Error,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

#[path = "dock_reset.rs"]
mod dock_reset;

pub type ConfigResult<T> = Result<T, Box<dyn Error>>;

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct AppConfig {
    #[serde(default = "legacy_general")]
    pub general: General,
    pub taskbar: Taskbar,
    pub island: Island,
    pub dock: Dock,
    pub visualizer: Visualizer,
    #[serde(default)]
    pub lyrics: DesktopLyrics,
    pub audio: Audio,
    pub devices: Devices,
    pub mail: Mail,
    pub quota: Quota,
    pub weather: Weather,
    pub recent_files: RecentFiles,
    pub clipboard: Clipboard,
    pub plugins: Plugins,
    pub wallpaper: Wallpaper,
    pub salary: Salary,
    #[serde(default)]
    pub aesthetics: DesktopAesthetics,
    #[serde(default)]
    pub widgets: DesktopWidgets,
    #[serde(default)]
    pub storage: Storage,
}

/// 统一存储目录覆盖配置（留空则使用默认路径，保持与旧配置兼容）。
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Storage {
    /// 自定义下载目录（留空默认 `<data_dir>/downloads`）。
    #[serde(skip_serializing_if = "String::is_empty")]
    pub download_dir: String,
    /// 自定义缓存目录（留空默认 `<data_dir>/cache`）。
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cache_dir: String,
    /// 自定义模型目录（留空默认 `<download_dir>/models`）。
    #[serde(skip_serializing_if = "String::is_empty")]
    pub models_dir: String,
}

/// 自定义主题中单个 Dock 容器的视觉快照。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct CustomThemeDockStyle {
    pub material: DockMaterial,
    pub corner_radius: u32,
    pub icon_glass_badge: bool,
    pub real_backdrop_blur: bool,
}

impl Default for CustomThemeDockStyle {
    fn default() -> Self {
        Self {
            material: DockMaterial::ModularPills,
            corner_radius: 22,
            icon_glass_badge: false,
            real_backdrop_blur: false,
        }
    }
}

/// 自定义主题中单条 Dock 栏的容器样式集合。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
#[derive(Default)]
pub struct CustomThemeDockBar {
    pub bar_id: String,
    pub containers: Vec<CustomThemeDockStyle>,
}


/// 用户自定义主题快照（老版本默认配置或用户自定义的视觉风格）。
/// 从自定义主题切换至内置主题前自动备份，切换回「自定义主题」时按勾选范围还原。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct CustomThemeSnapshot {
    pub settings_theme: String,
    pub settings_accent: String,
    pub island_theme_mode: String,
    pub island_material_skin: String,
    pub island_face_skin: String,
    pub glass_refraction: bool,
    pub glass_blur_strength: u32,
    pub real_backdrop_blur: bool,
    pub unified_material: String,
    pub ambient_particles: String,
    pub widgets_material: String,
    pub widgets_ambient: bool,
    pub widgets_adaptive_ink: bool,
    pub taskbar_desktop_mode: String,
    pub taskbar_corner_radius: u32,
    pub taskbar_accent_tint: bool,
    pub taskbar_accent_color: String,
    pub dock_bars: Vec<CustomThemeDockBar>,
}

impl Default for CustomThemeSnapshot {
    fn default() -> Self {
        Self {
            settings_theme: "system".into(),
            settings_accent: "violet".into(),
            island_theme_mode: "auto".into(),
            island_material_skin: "default".into(),
            island_face_skin: "dots".into(),
            glass_refraction: true,
            glass_blur_strength: 62,
            real_backdrop_blur: false,
            unified_material: "liquid_glass".into(),
            ambient_particles: "off".into(),
            widgets_material: "glass".into(),
            widgets_ambient: false,
            widgets_adaptive_ink: false,
            taskbar_desktop_mode: "clear".into(),
            taskbar_corner_radius: 12,
            taskbar_accent_tint: false,
            taskbar_accent_color: "#38BDF8".into(),
            dock_bars: Vec::new(),
        }
    }
}

/// 全局桌面美学、真玻璃材质与环境联动配置。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct DesktopAesthetics {
    /// 启用 Windows 合成器级实时背景毛玻璃（覆盖 Dock、灵动岛等原生浮窗）。
    pub real_backdrop_blur: bool,
    /// 启用 Liquid Glass 液态玻璃边缘折射与镜面高光。
    pub glass_refraction: bool,
    /// 玻璃模糊与通透强度（0..=100）。
    pub glass_blur_strength: u32,
    /// 启用壁纸驱动的全局环境美学联动（动态同步主色与明暗）。
    pub ambient_color_sync: bool,
    /// 按本地昼夜时段自动切换深浅外观（07:00-19:00 浅色，其余深色）。
    pub auto_day_night_theme: bool,
    /// 一键隐藏 Windows 原生桌面图标（关闭或退出 Lumi 时自动恢复）。
    pub hide_desktop_icons: bool,
    /// 系统音量/亮度/大小写切换时通过灵动岛统一视觉提示。
    pub osd_takeover_volume_brightness: bool,
    /// 桌面微氛围粒子：off / auto_weather / rain / snow / sakura / fireflies。
    pub ambient_particles: String,
    /// 当前激活的一键桌面方案 ID（custom / liquid_glass_light / obsidian_midnight / cyber_neon / forest_cream / macos_studio / warm_paper / anodized_studio / editorial_borderless）。
    pub active_theme_preset: String,
    /// 全局统一物理材质 ID（liquid_glass / acrylic / mica / metal / paper / obsidian / borderless），
    /// 供桌面组件与选择 Follow 的 Dock 同步共享。
    pub unified_material: String,
    /// 用户自定义主题快照（老版本配置 / 用户自定义的视觉风格）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_theme: Option<CustomThemeSnapshot>,
}

impl Default for DesktopAesthetics {
    fn default() -> Self {
        Self {
            real_backdrop_blur: false,
            glass_refraction: true,
            glass_blur_strength: 62,
            ambient_color_sync: false,
            auto_day_night_theme: false,
            hide_desktop_icons: false,
            osd_takeover_volume_brightness: false,
            ambient_particles: "off".into(),
            active_theme_preset: "custom".into(),
            unified_material: "liquid_glass".into(),
            custom_theme: None,
        }
    }
}

/// 自由桌面小组件画布配置（挂载在 WorkerW 桌面层，零 WebView 开销，按需加载）。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct DesktopWidgets {
    /// 桌面小组件总开关（默认关闭，按需创建桌面渲染层）。
    pub enabled: bool,
    /// 目标显示器：primary / secondary。
    pub monitor: String,
    /// 全屏应用或游戏时自动暂停绘制。
    pub fullscreen_pause: bool,
    /// 艺术桌面时钟开关。
    pub clock_enabled: bool,
    /// 时钟风格（向后兼容旧配置：modern / serif / minimal_typo / flip_card / glass_pill，
    /// 也可通过 `cards[0].style_variant` 指定新版变体）。
    pub clock_style: String,
    /// 时钟水平位置百分比（0..=100）。
    pub clock_x_pct: u32,
    /// 时钟垂直位置百分比（0..=100）。
    pub clock_y_pct: u32,
    /// 时钟缩放百分比（60..=180）。
    pub clock_scale: u32,
    /// 时钟显示秒数。
    pub clock_show_seconds: bool,
    /// 时钟显示日期与星期。
    pub clock_show_date: bool,
    /// 独立桌面音乐唱片卡片开关。
    pub lyric_card_enabled: bool,
    pub lyric_card_x_pct: u32,
    pub lyric_card_y_pct: u32,
    /// 玻璃硬件仪表盘（CPU / 内存）开关。
    pub system_ring_enabled: bool,
    pub system_ring_x_pct: u32,
    pub system_ring_y_pct: u32,
    /// 极简倒数日/专注便签卡片开关。
    pub countdown_enabled: bool,
    pub countdown_title: String,
    pub countdown_target_date: String,
    /// 多条倒数日记录；当前选中项同步至 `countdown_title` 与 `countdown_target_date`。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub countdown_items: Vec<crate::desktop_layout::CountdownItem>,
    /// 当前桌面倒数日展示的记录索引。
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub countdown_active_index: usize,
    pub countdown_x_pct: u32,
    pub countdown_y_pct: u32,
    /// 旧版的四个开关及坐标仍按原键读取，新字段由 serde 默认值补齐。
    pub calendar_enabled: bool,
    pub weather_enabled: bool,
    pub battery_enabled: bool,
    pub todo_enabled: bool,
    /// 陪伴聊天桌面小组件开关（默认关闭）。
    pub companion_enabled: bool,
    /// 载体 B：独立桌面歌词组件开关（默认关闭，与 `lyric_card_enabled` 唱片卡片独立）。
    pub lyrics_widget_enabled: bool,
    /// 载体 B 专属：是否显示音乐播控栏（默认关闭；载体 A 桌面歌词栏绝不包含播控）。
    pub lyrics_widget_show_controls: bool,
    /// 载体 B 复用 `lumi-lyrics` 的 7 式歌词样式 ID。
    pub lyrics_widget_style: String,
    #[serde(deserialize_with = "crate::desktop_layout::deserialize_cards")]
    pub cards: [crate::desktop_layout::Card; crate::desktop_layout::COUNT],
    #[serde(skip_serializing_if="Vec::is_empty")]
    pub instances: Vec<crate::desktop_layout::Instance>,
    #[serde(skip_serializing_if="Vec::is_empty")]
    pub layouts: Vec<crate::desktop_layout::SavedLayout>,
    #[serde(skip_serializing_if="std::ops::Not::not")]
    pub adaptive_ink:bool,
    pub material: String,
    /// 全局桌面组件外观明暗模式：`""`/`"follow"`（跟随系统/昼夜/壁纸）、`"light"`（白色）、`"dark"`（暗色）。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub theme_mode: String,
    /// 静默时降低卡片不透明度，指针靠近恢复；旧配置保持清晰。
    pub ambient: bool,
    /// P5A 新增持续动效全局开关（默认关闭，遵循系统减少动画偏好）。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub motion_enabled: bool,
    pub avoid: bool,
    pub todos: Vec<crate::desktop_layout::Todo>,
    // P5B 8 类扩展组件开关（默认全部关闭，按需加载）
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub focus_enabled: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub note_enabled: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub photo_enabled: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mixer_enabled: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub aiquota_enabled: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub parcel_enabled: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub water_enabled: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mail_enabled: bool,
    // P5B 本地状态字段（默认空/标准值，旧配置无损读取；导出主题时排除私人内容）
    #[serde(default = "default_focus_minutes", skip_serializing_if = "is_default_focus_minutes")]
    pub focus_minutes: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub focus_task: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note_text: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub photo_dir: String,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub water_ml: u32,
    #[serde(default = "default_water_goal_ml", skip_serializing_if = "is_default_water_goal_ml")]
    pub water_goal_ml: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub water_date: String,
}

impl Default for DesktopWidgets {
    fn default() -> Self {
        Self {
            enabled: false,
            monitor: "primary".into(),
            fullscreen_pause: true,
            clock_enabled: true,
            clock_style: "modern".into(),
            clock_x_pct: 50,
            clock_y_pct: 22,
            clock_scale: 100,
            clock_show_seconds: false,
            clock_show_date: true,
            lyric_card_enabled: false,
            lyric_card_x_pct: 18,
            lyric_card_y_pct: 78,
            system_ring_enabled: false,
            system_ring_x_pct: 82,
            system_ring_y_pct: 78,
            countdown_enabled: false,
            countdown_title: "专注当下".into(),
            countdown_target_date: String::new(),
            countdown_items: Vec::new(),
            countdown_active_index: 0,
            countdown_x_pct: 82,
            countdown_y_pct: 24,
            calendar_enabled: false,
            weather_enabled: false,
            battery_enabled: false,
            todo_enabled: false,
            companion_enabled: false,
            lyrics_widget_enabled: false,
            lyrics_widget_show_controls: false,
            lyrics_widget_style: "fluid".into(),
            cards: Default::default(),
            instances:vec![],layouts:vec![],adaptive_ink:false,
            material: "glass".into(),
            theme_mode: String::new(),
            ambient: false,
            motion_enabled: false,
            avoid: true,
            todos: Vec::new(),
            focus_enabled: false,
            note_enabled: false,
            photo_enabled: false,
            mixer_enabled: false,
            aiquota_enabled: false,
            parcel_enabled: false,
            water_enabled: false,
            mail_enabled: false,
            focus_minutes: default_focus_minutes(),
            focus_task: String::new(),
            note_text: String::new(),
            photo_dir: String::new(),
            water_ml: 0,
            water_goal_ml: default_water_goal_ml(),
            water_date: String::new(),
        }
    }
}

fn is_zero_usize(v: &usize) -> bool {
    *v == 0
}

fn default_focus_minutes() -> u32 {
    25
}

fn is_default_focus_minutes(v: &u32) -> bool {
    *v == default_focus_minutes()
}

fn default_water_goal_ml() -> u32 {
    2000
}

fn is_default_water_goal_ml(v: &u32) -> bool {
    *v == default_water_goal_ml()
}

impl DesktopWidgets {
    /// 读取规范化的倒数日列表；旧配置仅有单条标题/日期时自动迁移为单元素列表。
    pub fn normalized_countdown_items(&self) -> Vec<crate::desktop_layout::CountdownItem> {
        if !self.countdown_items.is_empty() {
            return self.countdown_items.clone();
        }
        let title = self.countdown_title.trim();
        let target_date = self.countdown_target_date.trim();
        if !target_date.is_empty() || (!title.is_empty() && title != "专注当下") {
            vec![crate::desktop_layout::CountdownItem {
                title: if title.is_empty() {
                    "专注当下".into()
                } else {
                    title.to_string()
                },
                target_date: target_date.to_string(),
            }]
        } else {
            Vec::new()
        }
    }

    /// 将当前选中的倒数日记录镜像至 `countdown_title` 与 `countdown_target_date`。
    pub fn sync_active_countdown_fields(&mut self) {
        if self.countdown_items.is_empty() {
            self.countdown_active_index = 0;
            self.countdown_title = "专注当下".into();
            self.countdown_target_date.clear();
            return;
        }
        let idx = self.countdown_active_index.min(self.countdown_items.len() - 1);
        self.countdown_active_index = idx;
        self.countdown_title = self.countdown_items[idx].title.clone();
        self.countdown_target_date = self.countdown_items[idx].target_date.clone();
    }

    /// 在多条倒数日记录间循环切换桌面显示项。
    pub fn step_active_countdown(&mut self, delta: isize) -> bool {
        let len = self.countdown_items.len();
        if len <= 1 {
            return false;
        }
        let cur = self.countdown_active_index.min(len - 1) as isize;
        let next = (cur + delta).rem_euclid(len as isize) as usize;
        self.countdown_active_index = next;
        self.sync_active_countdown_fields();
        true
    }
}

#[cfg(test)]
mod countdown_tests {
    use super::DesktopWidgets;
    use crate::desktop_layout::CountdownItem;

    #[test]
    fn countdown_items_migrate_roundtrip_and_step() {
        // 空列表序列化不输出新增字段，保持旧 TOML 整洁。
        let empty = DesktopWidgets::default();
        let encoded = toml::to_string(&empty).unwrap();
        assert!(!encoded.contains("countdown_items"));
        assert!(!encoded.contains("countdown_active_index"));

        // 旧配置单条倒数日自动迁移。
        let legacy = DesktopWidgets {
            countdown_title: "新年".into(),
            countdown_target_date: "2027-01-01".into(),
            ..Default::default()
        };
        let migrated = legacy.normalized_countdown_items();
        assert_eq!(migrated.len(), 1);
        assert_eq!(migrated[0].title, "新年");
        assert_eq!(migrated[0].target_date, "2027-01-01");

        // 多条记录往返序列化与循环切换。
        let mut multi = DesktopWidgets {
            countdown_items: vec![
                CountdownItem {
                    title: "A".into(),
                    target_date: "2027-02-01".into(),
                },
                CountdownItem {
                    title: "B".into(),
                    target_date: "2027-03-01".into(),
                },
            ],
            countdown_active_index: 0,
            ..Default::default()
        };
        multi.sync_active_countdown_fields();
        assert_eq!(multi.countdown_title, "A");
        assert!(multi.step_active_countdown(1));
        assert_eq!(multi.countdown_active_index, 1);
        assert_eq!(multi.countdown_title, "B");
        assert!(multi.step_active_countdown(1));
        assert_eq!(multi.countdown_active_index, 0);
        assert!(multi.step_active_countdown(-1));
        assert_eq!(multi.countdown_active_index, 1);

        let decoded: DesktopWidgets = toml::from_str(&toml::to_string(&multi).unwrap()).unwrap();
        assert_eq!(decoded.countdown_items.len(), 2);
        assert_eq!(decoded.countdown_active_index, 1);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SalaryUnit {
    #[default]
    Second,
    Minute,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Salary {
    pub monthly_pay: f64,
    pub paid_days: f64,
    pub work_minutes: u32,
    pub start_minute: u32,
    pub unit: SalaryUnit,
    pub show_compact: bool,
}

impl Default for Salary {
    fn default() -> Self {
        Self {
            monthly_pay: 0.0,
            paid_days: 21.75,
            work_minutes: 480,
            start_minute: 540,
            unit: SalaryUnit::Second,
            show_compact: false,
        }
    }
}

impl Salary {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !(0.0..=100_000_000.0).contains(&self.monthly_pay) {
            return Err("月薪须在 0 至 100,000,000 元之间");
        }
        if !(1.0..=31.0).contains(&self.paid_days) {
            return Err("计薪天数须在 1 至 31 天之间");
        }
        if !(1..=1440).contains(&self.work_minutes) {
            return Err("每日工时须在 1 至 1440 分钟之间");
        }
        if self.start_minute >= 1440 {
            return Err("上班时间须在 00:00 至 23:59 之间");
        }
        Ok(())
    }

    pub fn start_label(self) -> String {
        format!("{:02}:{:02}", self.start_minute / 60, self.start_minute % 60)
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct General {
    /// 设置中心独立来源只保存在本机，老配置沿用原生界面。
    #[serde(
        default = "original_material",
        skip_serializing_if = "is_original_material"
    )]
    pub settings_material: String,
    /// 部分应用时，窗口跟随方案材质，桌面仍使用原有统一值。
    #[serde(skip_serializing_if = "String::is_empty")]
    pub settings_scheme_material: String,
    /// 设置中心自定义背景照片路径（仅本机生效，不随主题包导出）。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub settings_background_image: String,
    pub settings_theme: String,
    pub settings_accent: String,
    pub settings_animations: bool,
    pub autostart: bool,
    /// 开启后使用 Windows 计划任务（登录触发 + 高于普通优先级）替代注册表 Run，跳过系统启动延迟提前自启
    pub autostart_high_priority: bool,
    pub exclude_from_capture: bool,
    pub oled_pixel_shift: bool,
    pub game_mode_suspend: bool,
    pub follow_system_proxy: bool,
    pub hotkey_open_chat: String,
    /// 插件全局快捷键覆盖表，键格式为 `"<plugin_id>:<hotkey_id>"`。
    /// 缺失键使用插件 `manifest.json` 的默认值；空字符串表示用户显式解绑。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub plugin_hotkeys: BTreeMap<String, String>,
}
fn original_material() -> String {
    "original".into()
}

fn is_original_material(value: &str) -> bool {
    value == "original"
}

fn legacy_general() -> General {
    General {
        settings_material: original_material(),
        ..General::default()
    }
}

impl Default for General {
    fn default() -> Self {
        Self {
            settings_material: "follow".into(),
            settings_scheme_material: String::new(),
            settings_background_image: String::new(),
            settings_theme: "system".into(),
            settings_accent: "violet".into(),
            settings_animations: true,
            autostart: false,
            autostart_high_priority: false,
            exclude_from_capture: false,
            oled_pixel_shift: false,
            game_mode_suspend: true,
            follow_system_proxy: true,
            hotkey_open_chat: "Alt+L".into(),
            plugin_hotkeys: BTreeMap::new(),
        }
    }
}

impl General {
    pub fn plugin_hotkey_key(plugin_id: &str, hotkey_id: &str) -> String {
        format!("{plugin_id}:{hotkey_id}")
    }

    /// 解析插件快捷键当前生效值：显式覆盖优先（含空串表示解绑），否则回退 manifest 默认值。
    pub fn resolve_plugin_hotkey<'a>(
        &'a self,
        plugin_id: &str,
        hotkey_id: &str,
        default_binding: &'a str,
    ) -> &'a str {
        let key = Self::plugin_hotkey_key(plugin_id, hotkey_id);
        self.plugin_hotkeys
            .get(&key)
            .map(String::as_str)
            .unwrap_or(default_binding)
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Taskbar {
    pub enabled: bool,
    pub use_win11_tap: bool,
    pub desktop_mode: String,
    pub maximized_mode: String,
    pub smart_scenes: bool,
    pub window_mode: String,
    pub search_mode: String,
    pub fullscreen_mode: String,
    pub custom_tint: bool,
    pub tint_hex: String,
    pub tint_opacity: u32,
    pub rules: String,
    pub layout: String,
    pub floating: bool,
    pub radius: u32,
    pub side_margin: u32,
    pub top_margin: u32,
    pub bottom_margin: u32,
    pub full_on_maximize: bool,
    pub hide_mode: String,
    pub show_delay: u32,
    pub hide_delay: u32,
    pub wake_edge: u32,
    pub middle_open: bool,
    pub double_desktop: bool,
    pub wheel_volume: bool,
    pub motion: String,
    pub wheel_desktop: bool,
    pub wheel_brightness: bool,
    pub individual_corners: bool,
    pub radius_tl: u32,
    pub radius_tr: u32,
    pub radius_bl: u32,
    pub radius_br: u32,
    pub separate_sides: bool,
    pub right_margin: u32,
    pub hide_apps: String,
    pub release_workarea: bool,
    pub show_duration_ms: u32,
    pub hide_duration_ms: u32,
    pub middle_action: String,
    pub double_action: String,
    pub clock_double_click: bool,
    pub corner_bl_action: String,
    pub corner_br_action: String,
    pub wallpaper_tint: bool,
    pub gradient_end_hex: String,
    pub separate_theme_modes: bool,
    pub light_desktop_mode: String,
    pub light_maximized_mode: String,
    pub hover_mode: String,
    pub battery_saver_downgrade: bool,
    pub rdp_downgrade: bool,
    pub border_width: u32,
    pub border_hex: String,
    pub border_opacity: u32,
    pub shadow_enabled: bool,
    pub segment_materials: bool,
    pub segment_left_mode: String,
    pub segment_center_mode: String,
    pub segment_right_mode: String,
    pub experimental_metrics: bool,
    pub taskbar_size: String,
    pub icon_spacing: u32,
    pub hide_widgets: bool,
    pub hide_search: bool,
    pub hide_task_view: bool,
    pub info_widget_enabled: bool,
    pub info_widget_mode: String,
    pub info_widget_side: String,
    pub info_widget_refresh_ms: u32,
}
impl Default for Taskbar {
    fn default() -> Self {
        Self {
            enabled: true,
            use_win11_tap: true,
            desktop_mode: "clear".into(),
            maximized_mode: "acrylic".into(),
            smart_scenes: true,
            window_mode: "inherit".into(),
            search_mode: "normal".into(),
            fullscreen_mode: "inherit".into(),
            custom_tint: false,
            tint_hex: "#181818".into(),
            tint_opacity: 40,
            rules: String::new(),
            layout: "keep".into(),
            floating: false,
            radius: 16,
            side_margin: 12,
            top_margin: 0,
            bottom_margin: 8,
            full_on_maximize: true,
            hide_mode: "system".into(),
            show_delay: 100,
            hide_delay: 500,
            wake_edge: 3,
            middle_open: false,
            double_desktop: false,
            wheel_volume: false,
            motion: "smooth".into(),
            wheel_desktop: false,
            wheel_brightness: false,
            individual_corners: false,
            radius_tl: 16,
            radius_tr: 16,
            radius_bl: 16,
            radius_br: 16,
            separate_sides: false,
            right_margin: 12,
            hide_apps: String::new(),
            release_workarea: false,
            show_duration_ms: 220,
            hide_duration_ms: 180,
            middle_action: "open_lumi".into(),
            double_action: "show_desktop".into(),
            clock_double_click: false,
            corner_bl_action: "none".into(),
            corner_br_action: "none".into(),
            wallpaper_tint: false,
            gradient_end_hex: "#2B4C7E".into(),
            separate_theme_modes: false,
            light_desktop_mode: "inherit".into(),
            light_maximized_mode: "inherit".into(),
            hover_mode: "inherit".into(),
            battery_saver_downgrade: false,
            rdp_downgrade: false,
            border_width: 0,
            border_hex: "#FFFFFF".into(),
            border_opacity: 28,
            shadow_enabled: false,
            segment_materials: false,
            segment_left_mode: "inherit".into(),
            segment_center_mode: "inherit".into(),
            segment_right_mode: "inherit".into(),
            experimental_metrics: false,
            taskbar_size: "system".into(),
            icon_spacing: 0,
            hide_widgets: false,
            hide_search: false,
            hide_task_view: false,
            info_widget_enabled: false,
            info_widget_mode: "net".into(),
            info_widget_side: "right".into(),
            info_widget_refresh_ms: 1000,
        }
    }
}

pub const TASKBAR_MATERIAL_MODES: [&str; 7] = [
    "clear", "blur", "acrylic", "normal", "mica", "solid", "gradient",
];

pub const TASKBAR_GESTURE_ACTIONS: [&str; 8] = [
    "open_lumi",
    "show_desktop",
    "task_manager",
    "toggle_island",
    "toggle_dock",
    "toggle_taskbar",
    "mute",
    "play_pause",
];

impl Taskbar {
    /// 任务栏和灵动岛按需共享宿主的鼠标钩子。关闭总开关时立即释放钩子，同时保留各子项配置。
    pub fn gestures_enabled(&self) -> bool {
        self.enabled
            && (self.middle_open
                || self.double_desktop
                || self.wheel_volume
                || self.wheel_desktop
                || self.wheel_brightness
                || self.clock_double_click)
    }

    /// 是否启用了任务栏热角动作。
    pub fn hot_corners_enabled(&self) -> bool {
        self.enabled && (self.corner_bl_action != "none" || self.corner_br_action != "none")
    }

    /// 任一场景、浅色独立配置、悬停或规则使用了渐变材质时返回 true。
    pub fn uses_gradient(&self) -> bool {
        self.desktop_mode == "gradient"
            || self.maximized_mode == "gradient"
            || self.window_mode == "gradient"
            || self.search_mode == "gradient"
            || self.fullscreen_mode == "gradient"
            || (self.separate_theme_modes
                && (self.light_desktop_mode == "gradient"
                    || self.light_maximized_mode == "gradient"))
            || self.hover_mode == "gradient"
            || (self.smart_scenes
                && self
                    .validated_rules()
                    .is_ok_and(|rules| rules.iter().any(|(_, mode)| mode == "gradient")))
    }

    /// 是否启用了需要独立覆盖层或 Shell 原生按钮隐藏的扩展。
    pub fn chrome_or_shell_enabled(&self) -> bool {
        self.enabled
            && (self.uses_gradient()
                || self.hover_mode != "inherit"
                || self.hide_widgets
                || self.hide_search
                || self.hide_task_view
                || self.info_widget_enabled)
    }

    /// 校验按应用隐藏列表，只接受安全的 .exe 文件名。
    pub fn validated_hide_apps(&self) -> Result<Vec<String>, &'static str> {
        let mut apps = Vec::new();
        if self.hide_apps.trim().is_empty() {
            return Ok(apps);
        }
        if self.hide_apps.len() > 4096 {
            return Err("按应用隐藏列表过长");
        }
        for entry in self.hide_apps.split([';', '；', ',', '，']) {
            let key = entry.trim().to_lowercase();
            if key.is_empty() {
                continue;
            }
            let valid = key.len() > 4
                && key.ends_with(".exe")
                && !key.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
                && !key.chars().any(char::is_control);
            if !valid {
                return Err("按应用隐藏仅支持 .exe 文件名，如 code.exe；chrome.exe");
            }
            if !apps.contains(&key) {
                apps.push(key);
            }
        }
        Ok(apps)
    }

    /// 设置中心和配置加载共用校验，只接受文件名或显示设备编号，不执行路径或命令。
    pub fn validated_rules(&self) -> Result<Vec<(String, String)>, &'static str> {
        if !["system", "always", "auto", "overlap", "maximized", "fullscreen", "app"]
            .contains(&self.hide_mode.as_str())
            || !["off", "gentle", "smooth", "spring"].contains(&self.motion.as_str())
            || self.show_delay > 2000
            || self.hide_delay > 5000
            || self.show_duration_ms > 1000
            || self.hide_duration_ms > 1000
            || !(1..=16).contains(&self.wake_edge)
            || !TASKBAR_GESTURE_ACTIONS.contains(&self.middle_action.as_str())
            || !TASKBAR_GESTURE_ACTIONS.contains(&self.double_action.as_str())
            || (self.corner_bl_action != "none"
                && !TASKBAR_GESTURE_ACTIONS.contains(&self.corner_bl_action.as_str()))
            || (self.corner_br_action != "none"
                && !TASKBAR_GESTURE_ACTIONS.contains(&self.corner_br_action.as_str()))
            || !["net", "system", "all"].contains(&self.info_widget_mode.as_str())
            || !["right", "left"].contains(&self.info_widget_side.as_str())
            || !(500..=5000).contains(&self.info_widget_refresh_ms)
        {
            return Err("任务栏隐藏、动画或手势参数无效");
        }
        let _ = self.validated_hide_apps()?;
        let modes = TASKBAR_MATERIAL_MODES;
        let is_mode_or_inherit = |m: &str| m == "inherit" || modes.contains(&m);
        if !modes.contains(&self.desktop_mode.as_str())
            || !modes.contains(&self.maximized_mode.as_str())
            || !modes.contains(&self.search_mode.as_str())
            || !is_mode_or_inherit(&self.window_mode)
            || !is_mode_or_inherit(&self.fullscreen_mode)
            || !is_mode_or_inherit(&self.light_desktop_mode)
            || !is_mode_or_inherit(&self.light_maximized_mode)
            || !is_mode_or_inherit(&self.hover_mode)
        {
            return Err("不支持的任务栏场景材质");
        }
        let valid_hex = |s: &str| {
            s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|v| v.is_ascii_hexdigit())
        };
        if !valid_hex(&self.tint_hex)
            || !valid_hex(&self.gradient_end_hex)
            || self.tint_opacity > 100
        {
            return Err("颜色须为 #RRGGBB，不透明度须在 0 到 100 之间");
        }
        let mut rules = Vec::new();
        if self.rules.trim().is_empty() { return Ok(rules); }
        if self.rules.len() > 4096 { return Err("任务栏规则过长"); }
        for entry in self.rules.split([';', '；']) {
            let (target, value) = entry.split_once('=').ok_or("示例：code.exe=blur；DISPLAY2=clear")?;
            let key = target.trim().to_lowercase();
            let mode = value.trim().to_ascii_lowercase();
            let display = key.strip_prefix("display").and_then(|n| n.parse::<u32>().ok())
                .is_some_and(|n| n > 0 && key == format!("display{n}"));
            let app = key.len() > 4 && key.ends_with(".exe")
                && !key.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
                && !key.chars().any(char::is_control);
            if !(display || app) || !modes.contains(&mode.as_str()) {
                return Err("使用应用名或 DISPLAY 编号，材质可选 clear、blur、acrylic、normal、mica、solid、gradient");
            }
            if rules.iter().any(|(old, _)| old == &key) { return Err("任务栏规则中的应用或屏幕重复"); }
            rules.push((key, mode));
        }
        Ok(rules)
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Island {
    pub enabled: bool,
    pub show_idle: bool,
    pub theme_mode: String,
    pub monitor: String,
    pub edge: String,
    pub style: String,
    pub expanded_size: IslandExpandedSize,
    pub custom_expanded_size: [u32; 2],
    pub app_open_policy: String,
    pub auto_avoidance: bool,
    pub squeeze_enabled: bool,
    pub squeeze_style: String,
    pub squeeze_thickness: u32,
    pub entrance_animation: String,
    pub robot_gestures: bool,
    pub hover_dwell_ms: u32,
    pub expand_duration_ms: u32,
    pub leave_grace_ms: u32,
    pub toast_duration_ms: u32,
    /// 仅控制已展开时由后台播放事件触发的切页。
    pub switch_to_music_when_expanded: bool,
    /// 仅影响搭子自动反馈，不影响工资计算及手动撒金币。
    pub salary_reactions: bool,
    /// 展开时设备环的显示上限，待机槽位独立配置。
    pub companion_device_limit: u32,
    /// 同账户多个模型的周期额度并排比较。
    pub compare_quota_windows: bool,
    /// 仅在没有插件动态或通知时显示，避免覆盖插件内容。
    pub companion_shelf: bool,
    /// 底部图标导航使用更高的标准面板，保留原尺寸和文字页签作为兼容模式。
    pub island_icon_nav: bool,
    pub quick_music_controls: bool,
    pub show_lyrics: bool,
    pub show_system_indicators: bool,
    pub show_overview_tab: bool,
    pub show_quota_tab: bool,
    pub show_device_tab: bool,
    pub show_standby_devices: bool,
    pub expanded_slots: Vec<IslandPanelSlot>,
    #[serde(deserialize_with = "deserialize_standby_icons")]
    pub standby_icons: [Vec<StandbyIcon>; 2],
    pub robot_expressions: bool,
    pub robot_companionship: bool,
    pub robot_companion_style: String,
    pub robot_face_motion: bool,
    /// 灵动岛无缝话泡开关（默认关闭，关闭时保持原生无气泡体验且零额外渲染开销）。
    pub robot_bubbles: bool,
    /// 灵动岛气泡停靠方向：`auto`（自动随停靠边下方指表情并避让镜像）或 `side`（侧翼齐平）。
    pub robot_bubble_position: String,
    /// 灵动岛气泡风格：`auto`（智能双轨，按场景自动匹配 4 种气泡）/ `side_pill` / `seamless` / `linear_bar` / `air_mist`。
    pub robot_bubble_style: String,
    /// L2 后台异步文案进货池与 L3 稀有节点实时生成配置（默认全关闭）。
    pub bubble_ai: BubbleAi,
    /// 私人陪伴偏好独立于可导出的人格包。
    #[serde(skip_serializing_if = "CompanionPreferences::is_default")]
    pub companion_preferences: CompanionPreferences,
    /// 灵动岛缩略态统一文字字号（DIP）。
    pub compact_font_size: u32,
    /// 灵动岛界面字体族（auto / misans / yahei / segoe）。
    pub font_family: String,
    /// 灵动岛表情区域左侧留白间距（DIP）。
    pub robot_padding_left: u32,
    /// 灵动岛表情区域右侧留白间距（DIP）。
    pub robot_padding_right: u32,
    /// 灵动岛材质皮肤：default（经典硬件黑）/ liquid_glass（液态透明玻璃）/ aurora_bar（极简流光条）。
    #[serde(default = "default_island_material_skin")]
    pub material_skin: String,
    /// 小生命表情外观皮肤：dots（经典三点）/ pixel（像素微光）/ minimal_line（极简线稿）。
    #[serde(default = "default_island_face_skin")]
    pub face_skin: String,
}

fn default_island_material_skin() -> String {
    "default".into()
}

fn default_island_face_skin() -> String {
    "dots".into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BubbleAiPreset {
    pub id: &'static str,
    /// 展示名（明确标注免费额度或按量收费）。
    pub label: &'static str,
    pub base_url: &'static str,
    pub default_model: &'static str,
    /// 该渠道常用/推荐模型列表（供设置中心下拉选择）。
    pub models: &'static [&'static str],
    /// 该渠道官方模型列表网页，方便用户查阅最新模型名。
    pub models_doc_url: &'static str,
    pub free_tier: bool,
}

/// 主流云端模型渠道预设（本地 Ollama 暂不接入，已在计划书留作备用）。
pub const BUBBLE_AI_PRESETS: &[BubbleAiPreset] = &[
    BubbleAiPreset {
        id: "gemini",
        label: "Google Gemini（免费额度）",
        base_url: "https://generativelanguage.googleapis.com/v1beta/openai",
        default_model: "gemini-2.5-flash-lite",
        models: &["gemini-2.5-flash-lite", "gemini-2.5-flash", "gemini-2.0-flash", "gemini-2.0-flash-lite"],
        models_doc_url: "https://ai.google.dev/gemini-api/docs/models",
        free_tier: true,
    },
    BubbleAiPreset {
        id: "zhipu",
        label: "智谱 BigModel（Flash 免费）",
        base_url: "https://open.bigmodel.cn/api/paas/v4",
        default_model: "glm-4-flash",
        models: &["glm-4-flash", "glm-4-flashx", "glm-4.5-flash", "glm-4-air"],
        models_doc_url: "https://open.bigmodel.cn/modelcenter/square",
        free_tier: true,
    },
    BubbleAiPreset {
        id: "siliconflow",
        label: "硅基流动（部分模型免费）",
        base_url: "https://api.siliconflow.cn/v1",
        default_model: "Qwen/Qwen2.5-7B-Instruct",
        models: &["Qwen/Qwen2.5-7B-Instruct", "Qwen/Qwen3-8B", "THUDM/glm-4-9b-chat", "deepseek-ai/DeepSeek-V3"],
        models_doc_url: "https://cloud.siliconflow.cn/models",
        free_tier: true,
    },
    BubbleAiPreset {
        id: "groq",
        label: "Groq（免费额度）",
        base_url: "https://api.groq.com/openai/v1",
        default_model: "llama-3.1-8b-instant",
        models: &["llama-3.1-8b-instant", "llama-3.3-70b-versatile", "qwen-qwq-32b", "gemma2-9b-it"],
        models_doc_url: "https://console.groq.com/docs/models",
        free_tier: true,
    },
    BubbleAiPreset {
        id: "openrouter",
        label: "OpenRouter（含免费/收费模型）",
        base_url: "https://openrouter.ai/api/v1",
        default_model: "google/gemini-2.0-flash-exp:free",
        models: &[
            "google/gemini-2.0-flash-exp:free",
            "meta-llama/llama-3.3-70b-instruct:free",
            "deepseek/deepseek-chat-v3-0324:free",
            "openai/gpt-4o-mini",
        ],
        models_doc_url: "https://openrouter.ai/models",
        free_tier: true,
    },
    BubbleAiPreset {
        id: "deepseek",
        label: "DeepSeek（按量收费）",
        base_url: "https://api.deepseek.com/v1",
        default_model: "deepseek-chat",
        models: &["deepseek-chat", "deepseek-reasoner"],
        models_doc_url: "https://api-docs.deepseek.com/quick_start/pricing",
        free_tier: false,
    },
    BubbleAiPreset {
        id: "qwen",
        label: "通义千问 DashScope（按量收费）",
        base_url: "https://dashscope.aliyuncs.com/compatible-mode/v1",
        default_model: "qwen-turbo",
        models: &["qwen-turbo", "qwen-plus", "qwen-flash", "qwen2.5-7b-instruct"],
        models_doc_url: "https://help.aliyun.com/zh/model-studio/models",
        free_tier: false,
    },
    BubbleAiPreset {
        id: "doubao",
        label: "火山方舟 / 豆包（按量收费）",
        base_url: "https://ark.cn-beijing.volces.com/api/v3",
        default_model: "doubao-lite-32k",
        models: &["doubao-lite-32k", "doubao-1-5-lite-32k-250115", "doubao-1-5-pro-32k-250115"],
        models_doc_url: "https://console.volcengine.com/ark/region:ark+cn-beijing/model",
        free_tier: false,
    },
    BubbleAiPreset {
        id: "moonshot",
        label: "月之暗面 Kimi（按量收费）",
        base_url: "https://api.moonshot.cn/v1",
        default_model: "moonshot-v1-8k",
        models: &["moonshot-v1-8k", "moonshot-v1-32k", "kimi-k2-0711-preview"],
        models_doc_url: "https://platform.moonshot.cn/docs/pricing/chat",
        free_tier: false,
    },
    BubbleAiPreset {
        id: "openai",
        label: "OpenAI（按量收费）",
        base_url: "https://api.openai.com/v1",
        default_model: "gpt-4o-mini",
        models: &["gpt-4o-mini", "gpt-4.1-mini", "gpt-4.1-nano", "gpt-5-nano"],
        models_doc_url: "https://platform.openai.com/docs/models",
        free_tier: false,
    },
    BubbleAiPreset {
        id: "claude_relay",
        label: "Claude / OpenAI 兼容中转（按量收费）",
        base_url: "",
        default_model: "claude-3-5-haiku-latest",
        models: &["claude-3-5-haiku-latest", "claude-3-7-sonnet-latest", "claude-sonnet-4-0"],
        models_doc_url: "https://docs.anthropic.com/en/docs/about-claude/models",
        free_tier: false,
    },
    BubbleAiPreset {
        id: "custom",
        label: "自定义 OpenAI 兼容（视渠道而定）",
        base_url: "",
        default_model: "",
        models: &[],
        models_doc_url: "https://openrouter.ai/models",
        free_tier: false,
    },
];

/// 单个 AI 模型渠道的独立账户与模型配置（按渠道 ID 隔离，切换渠道不串数据）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct BubbleAiProviderProfile {
    /// 该渠道独立的 API Key。
    pub api_key: String,
    /// 该渠道独立的自定义 Base URL；留空时使用渠道预设地址。
    pub base_url: String,
    /// 该渠道独立选择的模型名；留空时使用渠道推荐模型。
    pub model: String,
    /// 通过 `/models` 接口拉取并缓存在该渠道下的模型列表。
    pub cached_models: Vec<String>,
}

/// 灵动岛气泡 AI 语言配置（L2 后台异步进货池 + L3 稀有节点实时生成，默认关闭）。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct BubbleAi {
    /// 旧配置留空时继承原有陪伴风格，分享时只序列化单个人格。
    #[serde(skip_serializing_if = "crate::persona::Library::is_empty")]
    pub personas: crate::persona::Library,
    /// L2：开启后台定时批量生成气泡文案并缓存至本地池（默认关闭）。
    pub l2_enabled: bool,
    /// L3：仅在稀有高价值节点实时请求模型，超时 1200ms 自动降级 L1（默认关闭）。
    pub l3_enabled: bool,
    /// 渠道预设 ID（见 `BUBBLE_AI_PRESETS`）。
    pub provider: String,
    /// 旧版兼容字段：自定义 Base URL（首次写入 `profiles` 时自动迁移）。
    pub base_url: String,
    /// 旧版兼容字段：自定义模型名（首次写入 `profiles` 时自动迁移）。
    pub model: String,
    /// 旧版兼容字段：API Key（首次写入 `profiles` 时自动迁移）。
    pub api_key: String,
    /// 按渠道 ID 独立隔离的账户、端点、模型名与在线模型缓存。
    pub profiles: std::collections::BTreeMap<String, BubbleAiProviderProfile>,
    #[serde(skip_serializing_if = "AiRoutes::is_default")]
    pub routes: AiRoutes,
    /// L2 后台补货冷却时间（小时，默认 6 小时，范围 1~48）。
    pub refill_cooldown_hours: u32,
    /// L2 单桶触发后台补货的最低余量水位（默认 3 条，范围 1~10）。
    pub low_watermark: u32,
    /// 可选自定义 Skill Markdown 文件路径；留空时自动检测 `config/bubble_ai_skill.md`。
    pub skill_md_path: String,
}

impl Default for BubbleAi {
    fn default() -> Self {
        Self {
            personas: Default::default(),
            l2_enabled: false,
            l3_enabled: false,
            provider: "gemini".into(),
            base_url: String::new(),
            model: String::new(),
            api_key: String::new(),
            profiles: std::collections::BTreeMap::new(),
            routes: AiRoutes::default(),
            refill_cooldown_hours: 6,
            low_watermark: 3,
            skill_md_path: String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum AiTask {
    Refill,
    Live,
    Persona,
}

/// 空值跟随默认渠道。单独指定时只允许使用对应渠道自己的凭据。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct AiRoutes {
    pub refill: String,
    pub live: String,
    pub persona: String,
}

impl AiRoutes {
    fn is_default(&self) -> bool {
        self == &Self::default()
    }
}

impl BubbleAi {
    pub fn for_task(&self, task: AiTask) -> Result<Self, &'static str> {
        let id = match task {
            AiTask::Refill => &self.routes.refill,
            AiTask::Live => &self.routes.live,
            AiTask::Persona => &self.routes.persona,
        };
        if id.is_empty() {
            if self.provider.trim().is_empty() {
                return Err("请在 AI 调度选择默认模型或为该任务指定渠道");
            }
            return Ok(self.clone());
        }
        if !BUBBLE_AI_PRESETS.iter().any(|p| p.id == id) || !self.has_configured_key(id) {
            return Err("请在 AI 调度为指定渠道配置 API Key");
        }
        let mut selected = self.clone();
        selected.ensure_migrated();
        selected.provider.clone_from(id);
        Ok(selected)
    }

    /// 检查指定 AI 任务所分配的渠道是否已在配置中填妥地址、模型与 API Key（非阻塞，供 UI 与调度守卫使用）。
    /// 不访问 Windows 凭据管理器；工作线程实际发起请求时仍以 `AiService::for_task` 为准。
    pub fn is_task_configured(&self, task: AiTask) -> bool {
        let Ok(selected) = self.for_task(task) else {
            return false;
        };
        !selected.resolved_base_url().trim().is_empty()
            && !selected.resolved_model().trim().is_empty()
            && selected.has_configured_key(selected.preset().id)
    }

    /// 缓存隔离只使用非密钥信息的摘要，不把密钥或地址写入桶名。
    pub fn pool_identity(&self, skill: &str) -> String {
        let id = if self.routes.refill.is_empty() { self.provider.as_str() } else { &self.routes.refill };
        let profile = self.profiles.get(id);
        let legacy = self.profiles.is_empty() && id == self.preset().id;
        let model = profile.map_or(if legacy { self.model.as_str() } else { "" }, |p| &p.model);
        let url = profile.map_or(if legacy { self.base_url.as_str() } else { "" }, |p| &p.base_url);
        self.personas.fingerprint(&format!("{id}\0{model}\0{url}\0{skill}"))
    }

    pub fn preset(&self) -> &'static BubbleAiPreset {
        BUBBLE_AI_PRESETS
            .iter()
            .find(|p| p.id.eq_ignore_ascii_case(self.provider.trim()))
            .unwrap_or(&BUBBLE_AI_PRESETS[0])
    }

    /// 若配置仍使用旧版顶层扁平字段，则自动迁移至当前渠道的独立 profile 中。
    pub fn ensure_migrated(&mut self) {
        if self.profiles.is_empty()
            && (!self.api_key.trim().is_empty()
                || !self.base_url.trim().is_empty()
                || !self.model.trim().is_empty())
        {
            let id = self.preset().id.to_owned();
            self.profiles.insert(
                id,
                BubbleAiProviderProfile {
                    api_key: std::mem::take(&mut self.api_key),
                    base_url: std::mem::take(&mut self.base_url),
                    model: std::mem::take(&mut self.model),
                    cached_models: Vec::new(),
                },
            );
        }
    }

    /// 读取指定渠道的独立档案；若尚未迁移且恰好为当前渠道则回退旧字段，绝不泄漏其他渠道数据。
    pub fn profile_for(&self, provider_id: &str) -> BubbleAiProviderProfile {
        if let Some(profile) = self.profiles.get(provider_id) {
            return profile.clone();
        }
        if self.profiles.is_empty() && provider_id.eq_ignore_ascii_case(self.preset().id) {
            return BubbleAiProviderProfile {
                api_key: self.api_key.clone(),
                base_url: self.base_url.clone(),
                model: self.model.clone(),
                cached_models: Vec::new(),
            };
        }
        BubbleAiProviderProfile::default()
    }

    pub fn active_profile(&self) -> BubbleAiProviderProfile {
        self.profile_for(self.preset().id)
    }

    pub fn active_profile_mut(&mut self) -> &mut BubbleAiProviderProfile {
        self.ensure_migrated();
        let id = self.preset().id.to_owned();
        self.profiles.entry(id).or_default()
    }

    pub fn has_configured_key(&self, provider_id: &str) -> bool {
        !self.profile_for(provider_id).api_key.trim().is_empty()
    }

    pub fn resolved_base_url(&self) -> &str {
        if self.provider.trim().is_empty() {
            return "";
        }
        let id = self.preset().id;
        if let Some(profile) = self.profiles.get(id) {
            let custom = profile.base_url.trim();
            if !custom.is_empty() {
                return custom;
            }
        } else if self.profiles.is_empty() {
            let custom = self.base_url.trim();
            if !custom.is_empty() {
                return custom;
            }
        }
        self.preset().base_url
    }

    pub fn resolved_model(&self) -> &str {
        if self.provider.trim().is_empty() {
            return "";
        }
        let id = self.preset().id;
        if let Some(profile) = self.profiles.get(id) {
            let custom = profile.model.trim();
            if !custom.is_empty() {
                return custom;
            }
        } else if self.profiles.is_empty() {
            let custom = self.model.trim();
            if !custom.is_empty() {
                return custom;
            }
        }
        self.preset().default_model
    }

    /// 优先使用当前渠道独立配置的 API Key，留空时回退读取 Windows 凭据管理器中的 `bubble_ai_api_key`。
    pub fn resolved_api_key(&self) -> Option<String> {
        if self.provider.trim().is_empty() {
            return None;
        }
        let active_key = self.active_profile().api_key;
        let trimmed = active_key.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
        crate::secrets::read("bubble_ai_api_key")
            .ok()
            .flatten()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IslandPanelSlot {
    Companion,
    Media,
    Weather,
    Quota,
    Devices,
    Workspace,
    Mail,
    Extensions,
    Empty,
}

impl IslandPanelSlot {
    pub const DEFAULT_ORDER: [Self; 8] = [
        Self::Companion, Self::Media, Self::Weather, Self::Quota, Self::Devices, Self::Workspace,
        Self::Mail, Self::Extensions,
    ];
    pub const MAX_EMPTY: usize = 2;

    pub fn label(self) -> &'static str {
        match self {
            Self::Companion => "搭子",
            Self::Media => "音乐",
            Self::Weather => "天气",
            Self::Quota => "额度",
            Self::Devices => "设备音频",
            Self::Workspace => "置物",
            Self::Mail => "邮箱",
            Self::Extensions => "扩展",
            Self::Empty => "空插槽",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RobotCompanionStyle {
    Quiet,
    Balanced,
    Playful,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IslandExpandedSize {
    #[default]
    Standard,
    Large,
    ExtraLarge,
    Custom,
}

impl Island {
    pub fn foreground_squeeze_enabled(&self) -> bool {
        self.app_open_policy == "click_only" && self.squeeze_enabled
    }

    pub const STANDARD_EXPANDED_SIZE: [u32; 2] = [512, 236];
    pub const MAX_EXPANDED_SIZE: [u32; 2] = [960, 480];

    pub fn expanded_slot_order(&self) -> Vec<IslandPanelSlot> {
        use IslandPanelSlot::*;
        if self.island_icon_nav && self.expanded_slots == IslandPanelSlot::DEFAULT_ORDER {
            return vec![Companion, Media, Weather, Quota, Devices, Mail, Workspace, Extensions];
        }
        let mut slots = Vec::with_capacity(IslandPanelSlot::DEFAULT_ORDER.len() + IslandPanelSlot::MAX_EMPTY);
        let mut empty = 0;
        for slot in self.expanded_slots.iter().copied().chain(IslandPanelSlot::DEFAULT_ORDER) {
            if slot == Empty {
                if empty < IslandPanelSlot::MAX_EMPTY {
                    slots.push(slot);
                    empty += 1;
                }
            } else if !slots.contains(&slot) {
                slots.push(slot);
            }
        }
        slots
    }

    pub fn expanded_dimensions(&self) -> [u32; 2] {
        match self.expanded_size {
            IslandExpandedSize::Standard if self.island_icon_nav => [520, 280],
            IslandExpandedSize::Large if self.island_icon_nav => [680, 344],
            IslandExpandedSize::ExtraLarge if self.island_icon_nav => [820, 400],
            IslandExpandedSize::Standard => Self::STANDARD_EXPANDED_SIZE,
            IslandExpandedSize::Large => [640, 300],
            IslandExpandedSize::ExtraLarge => [768, 360],
            IslandExpandedSize::Custom => self.custom_expanded_size,
        }
    }

    pub fn companion_style(&self) -> RobotCompanionStyle {
        match self.robot_companion_style.as_str() {
            "quiet" => RobotCompanionStyle::Quiet,
            "balanced" => RobotCompanionStyle::Balanced,
            _ => RobotCompanionStyle::Playful,
        }
    }

    pub fn compact_font_size_f32(&self) -> f32 {
        self.compact_font_size.clamp(10, 15) as f32
    }
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum StandbyIcon {
    #[default]
    AutoDevice,
    Hidden,
    Empty,
    Quota,
    Device { id: String, name: String },
}

impl StandbyIcon {
    pub fn same_target(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Device { id, .. }, Self::Device { id: other_id, .. }) => id == other_id,
            _ => self == other,
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StandbySlotCompat {
    Single(StandbyIcon),
    Many(Vec<StandbyIcon>),
}

fn deserialize_standby_icons<'de, D>(deserializer: D) -> Result<[Vec<StandbyIcon>; 2], D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = <[StandbySlotCompat; 2]>::deserialize(deserializer)?;
    Ok(raw.map(|entry| match entry {
        StandbySlotCompat::Single(StandbyIcon::Hidden) => Vec::new(),
        StandbySlotCompat::Single(icon) => vec![icon],
        StandbySlotCompat::Many(icons) => icons
            .into_iter()
            .filter(|icon| !matches!(icon, StandbyIcon::Hidden))
            .collect(),
    }))
}

fn is_zero_u32(value: &u32) -> bool {
    *value == 0
}

/// 灵动岛主动打扰程度（5 档）：统一控制主动气泡频率、桌面场景感知、自主心流与 L3 每日额度。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ProactivityLevel {
    /// 静默：仅响应摸头、长按、轻戳等手动互动，关闭 L3 与主动冒泡。
    Silent,
    /// 克制：仅时间与专注提醒，L3 2 次/天。
    Restrained,
    /// 适中（默认）：日常感知开口 + 场景感知，L3 8 次/天。
    #[default]
    Balanced,
    /// 活跃：全面开口 + 发呆碎碎念，L3 18 次/天。
    Lively,
    /// 粘人：高频自主心流 + 即时接话，L3 30 次/天。
    Clingy,
}

impl ProactivityLevel {
    pub const ALL: [Self; 5] = [
        Self::Silent,
        Self::Restrained,
        Self::Balanced,
        Self::Lively,
        Self::Clingy,
    ];

    pub fn from_index(index: i32) -> Self {
        Self::ALL
            .get(index.max(0) as usize)
            .copied()
            .unwrap_or_default()
    }

    pub fn index(self) -> i32 {
        match self {
            Self::Silent => 0,
            Self::Restrained => 1,
            Self::Balanced => 2,
            Self::Lively => 3,
            Self::Clingy => 4,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Silent => "静默",
            Self::Restrained => "克制",
            Self::Balanced => "适中",
            Self::Lively => "活跃",
            Self::Clingy => "粘人",
        }
    }

    pub fn summary(self) -> &'static str {
        match self {
            Self::Silent => "仅手动交互 · L3 关闭",
            Self::Restrained => "时间/专注提醒 · L3 2次/天",
            Self::Balanced => "日常开口 · 场景感知 · L3 8次/天",
            Self::Lively => "全面开口 · 碎碎念 · L3 18次/天",
            Self::Clingy => "高频心流 · 即时接话 · L3 30次/天",
        }
    }

    pub fn suggested_interval_secs(self) -> u32 {
        match self {
            Self::Silent => 300,
            Self::Restrained => 120,
            Self::Balanced => 30,
            Self::Lively => 15,
            Self::Clingy => 15,
        }
    }

    pub fn l3_daily_limit(self) -> u8 {
        match self {
            Self::Silent => 0,
            Self::Restrained => 2,
            Self::Balanced => 8,
            Self::Lively => 18,
            Self::Clingy => 30,
        }
    }

    pub fn allow_ambient(self) -> bool {
        !matches!(self, Self::Silent)
    }

    pub fn allow_scene_awareness(self) -> bool {
        matches!(self, Self::Balanced | Self::Lively | Self::Clingy)
    }

    pub fn allow_daydream_bubble(self) -> bool {
        matches!(self, Self::Lively | Self::Clingy)
    }

    /// L1 单事件冷却倍率（数值越小越容易再次触发）。
    pub fn cooldown_scale(self) -> f32 {
        match self {
            Self::Silent => 2.0,
            Self::Restrained => 1.5,
            Self::Balanced => 1.0,
            Self::Lively => 0.55,
            Self::Clingy => 0.35,
        }
    }

    /// L1 开口概率倍率（数值越大越容易开口）。
    pub fn prob_scale(self) -> f32 {
        match self {
            Self::Silent => 0.0,
            Self::Restrained => 0.75,
            Self::Balanced => 1.0,
            Self::Lively => 1.3,
            Self::Clingy => 1.55,
        }
    }
}

/// 气泡融入陪伴聊天的呈现方式（3 档）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BubbleChatSyncMode {
    /// 轻量引用：仅底栏引用，回复后入历史。
    #[default]
    Quote,
    /// 融入对话流：直接入流，未读最多保留 2 条。
    Stream,
    /// 双模式：碎碎念引用，重点气泡入流。
    Both,
}

impl BubbleChatSyncMode {
    pub const ALL: [Self; 3] = [Self::Quote, Self::Stream, Self::Both];

    pub fn from_index(index: i32) -> Self {
        Self::ALL
            .get(index.max(0) as usize)
            .copied()
            .unwrap_or_default()
    }

    pub fn index(self) -> i32 {
        match self {
            Self::Quote => 0,
            Self::Stream => 1,
            Self::Both => 2,
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Quote => "仅底栏引用，回复后入历史",
            Self::Stream => "直接入流，未读最多保留 2 条",
            Self::Both => "碎碎念引用，重点气泡入流",
        }
    }
}

/// 只持久化用户选择，不写入互动次数、时间或气泡内容。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct CompanionPreferences {
    /// 仅保存开关和行为选择，经历正文另行加密。
    pub lively: bool,
    pub encounters: bool,
    pub bonds: bool,
    pub bond_revision: u32,
    pub temperaments: std::collections::BTreeMap<String, u8>,
    pub enabled: bool,
    pub adaptive: bool,
    pub interval_minutes: u16,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub interval_seconds: u32,
    pub personal_minutes: std::collections::BTreeMap<String, u16>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub personal_seconds: std::collections::BTreeMap<String, u32>,
    /// 主动打扰程度（5 档：静默 / 克制 / 适中 / 活跃 / 粘人）。
    pub proactivity: ProactivityLevel,
    /// 忙碌时自动降噪（连续打字 / 高活跃期减少非关心气泡）。
    #[serde(default = "default_true")]
    pub busy_mute: bool,
    /// 全屏或系统勿扰模式下自动静音气泡。
    #[serde(default = "default_true")]
    pub fullscreen_mute: bool,
    /// 气泡融入陪伴聊天总开关。
    #[serde(default = "default_true")]
    pub chat_sync_enabled: bool,
    /// 气泡融入陪伴聊天的方式（轻量引用 / 融入对话流 / 双模式）。
    pub chat_sync_mode: BubbleChatSyncMode,
    /// 点击陪伴气泡直接拉起融合聊天续聊。
    #[serde(default = "default_true")]
    pub click_to_chat: bool,
    /// 隐私保护：融入聊天的气泡仅内存展示，不写入持久化聊天历史。
    #[serde(default = "default_true")]
    pub chat_sync_privacy_guard: bool,
}

impl Default for CompanionPreferences {
    fn default() -> Self {
        Self {
            lively: false,
            encounters: false,
            bonds: false,
            bond_revision: 0,
            temperaments: std::collections::BTreeMap::new(),
            enabled: false,
            adaptive: false,
            interval_minutes: 0,
            interval_seconds: 0,
            personal_minutes: std::collections::BTreeMap::new(),
            personal_seconds: std::collections::BTreeMap::new(),
            proactivity: ProactivityLevel::Balanced,
            busy_mute: true,
            fullscreen_mute: true,
            chat_sync_enabled: true,
            chat_sync_mode: BubbleChatSyncMode::Quote,
            click_to_chat: true,
            chat_sync_privacy_guard: true,
        }
    }
}

impl CompanionPreferences {
    pub const MIN_INTERVAL_SECS: u32 = 5;
    pub const MAX_INTERVAL_SECS: u32 = 3600;

    fn is_default(&self) -> bool { self == &Self::default() }

    /// 通用主动气泡最短间隔（秒），优先读取秒级配置，缺省时兼容旧版分钟字段。
    pub fn global_interval_secs(&self) -> u64 {
        if self.interval_seconds > 0 {
            u64::from(self.interval_seconds.clamp(Self::MIN_INTERVAL_SECS, 86_400))
        } else {
            u64::from(self.interval_minutes.clamp(1, 1440)) * 60
        }
    }

    /// 指定人格的自定义最短间隔（秒），未配置时返回 `None`。
    pub fn personal_interval_secs(&self, id: &str) -> Option<u64> {
        if let Some(&secs) = self.personal_seconds.get(id)
            && secs > 0
        {
            Some(u64::from(secs.clamp(Self::MIN_INTERVAL_SECS, 86_400)))
        } else {
            self.personal_minutes
                .get(id)
                .copied()
                .filter(|&m| m > 0)
                .map(|m| u64::from(m.clamp(1, 1440)) * 60)
        }
    }

    pub fn interval(&self, id: &str) -> u64 {
        // 人格可以更安静，但不能突破全局打扰上限。
        let global = self.global_interval_secs();
        self.personal_interval_secs(id).map_or(global, |personal| global.max(personal))
    }
}

impl Default for Island {
    fn default() -> Self {
        Self {
            show_overview_tab: true,
            show_quota_tab: true,
            show_device_tab: true,
            show_standby_devices: true,
            expanded_slots: IslandPanelSlot::DEFAULT_ORDER.to_vec(),
            standby_icons: [vec![StandbyIcon::AutoDevice], vec![StandbyIcon::AutoDevice]],
            robot_expressions: true,
            robot_companionship: true,
            robot_companion_style: "playful".into(),
            robot_face_motion: true,
            robot_bubbles: false,
            robot_bubble_position: "auto".into(),
            robot_bubble_style: "auto".into(),
            bubble_ai: BubbleAi::default(),
            companion_preferences: CompanionPreferences::default(),
            compact_font_size: 12,
            font_family: "auto".into(),
            robot_padding_left: 14,
            robot_padding_right: 14,
            material_skin: default_island_material_skin(),
            face_skin: default_island_face_skin(),
            enabled: true,
            show_idle: true,
            theme_mode: "auto".into(),
            monitor: "primary".into(),
            edge: "top".into(),
            style: "notch".into(),
            expanded_size: IslandExpandedSize::Standard,
            custom_expanded_size: Self::STANDARD_EXPANDED_SIZE,
            app_open_policy: "click_only".into(),
            auto_avoidance: true,
            squeeze_enabled: true,
            squeeze_style: "auto".into(),
            squeeze_thickness: 10,
            entrance_animation: "robot_pull".into(),
            robot_gestures: true,
            hover_dwell_ms: 100,
            expand_duration_ms: 260,
            leave_grace_ms: 260,
            toast_duration_ms: 2500,
            switch_to_music_when_expanded: false,
            salary_reactions: true,
            companion_device_limit: 4,
            compare_quota_windows: true,
            companion_shelf: true,
            island_icon_nav: true,
            quick_music_controls: true,
            show_lyrics: true,
            show_system_indicators: true,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SpectrumSizeMode {
    #[default]
    Standard,
    #[serde(alias = "half_screen")]
    HalfWidth,
    #[serde(alias = "full_screen")]
    FullWidth,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Visualizer {
    pub source: String,
    pub response: String,
    pub display: String,
    pub pause_fullscreen: bool,
    pub battery_saver: bool,
    pub live_preview: bool,
    pub enabled: bool,
    pub mount: String,
    pub style: String,
    pub palette: String,
    pub anchor: String,
    pub size_mode: SpectrumSizeMode,
    pub height_px: f32,
    pub sensitivity: f32,
    pub damping_decay: f32,
    pub presence_scale: f32,
    pub edge_feather_ratio: f32,
    pub opacity: f32,
    pub idle_breathing: bool,
    pub bar_count: u32,
    pub sync_album_color: bool,
    /// Top-left DIPs relative to the selected monitor work area.
    pub position: Option<[f32; 2]>,
    /// Manually set width and height in DIPs.
    pub size: Option<[f32; 2]>,
    pub drag_unlocked: bool,
    pub topmost: bool,
    pub flipped: bool,
    pub color_rgb: Option<[u8; 3]>,
}
impl Visualizer {
    pub fn is_floating(&self) -> bool {
        self.anchor == "floating"
    }

    pub fn can_edit_layout(&self) -> bool {
        self.drag_unlocked
            && self.size_mode == SpectrumSizeMode::Standard
            && self.is_floating()
            && self.mount != "embedded_only"
    }

    pub const SOURCES: [&'static str; 10] = ["system", "cloudmusic.exe", "qqmusic.exe", "spotify.exe", "kugou.exe", "kwmusic.exe", "bodian_pc.exe", "chrome.exe", "msedge.exe", "firefox.exe"];

    // 保留单音源的存储形式，多选只允许白名单中的进程名，系统输出互斥。
    fn valid_sources(&self) -> bool {
        if self.source == "system" { return true; }
        let mut seen = Vec::new();
        for name in self.source.split(',') {
            if !Self::SOURCES[1..].contains(&name) || seen.contains(&name) { return false; }
            seen.push(name);
        }
        true
    }

    pub fn toggle_source(&mut self, name: &str) {
        let selected = |item: &str| self.source.split(',').any(|s| s == item);
        let names = Self::SOURCES[1..].iter().copied()
            .filter(|&item| selected(item) != (item == name)).collect::<Vec<_>>();
        self.source = if name == "system" || names.is_empty() { "system".into() } else { names.join(",") };
    }

    /// 判断媒体会话来源是否命中频谱音源白名单；选择系统输出时放行所有音源。
    pub fn source_matches_app(filter: &str, source_app: &str) -> bool {
        let lower = source_app.to_ascii_lowercase();
        filter.split(',').any(|name| {
            let source = name.trim().trim_end_matches(".exe").to_ascii_lowercase();
            if source.is_empty() || source == "system" {
                return true;
            }
            if lower
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .any(|part| part == source)
            {
                return true;
            }
            match source.as_str() {
                "cloudmusic" => {
                    source_app == "网易云音乐"
                        || lower.contains("cloudmusic")
                        || lower.contains("netease")
                }
                "qqmusic" => source_app == "QQ音乐" || lower.contains("qqmusic"),
                "spotify" => lower.contains("spotify"),
                "kugou" => source_app == "酷狗音乐" || lower.contains("kugou"),
                "kwmusic" => {
                    source_app == "酷我音乐"
                        || lower.contains("kwmusic")
                        || lower.contains("kuwo")
                }
                "bodian_pc" => source_app == "波点音乐" || lower.contains("bodian"),
                "msedge" => lower.contains("msedge") || lower.contains("microsoftedge"),
                _ => false,
            }
        })
    }

    pub fn matches_media_source(&self, source_app: &str) -> bool {
        Self::source_matches_app(&self.source, source_app)
    }

    pub fn is_borderless(&self) -> bool {
        Self::SPECTRUM_STYLES.contains(&self.spectrum_style())
    }

    pub const SPECTRUM_STYLES: [&'static str; 9] = ["aurora_curtain", "liquid_timeline", "mirror_lake", "silk_horizon", "acoustic_contours", "frosted_pillars", "aurora_mirror", "symphony_wings", "mirrored_strings"];

    /// 旧配置保持原值，显示和绘制共用同一映射，避免切换其他设置时改写用户偏好。
    pub fn spectrum_style(&self) -> &str {
        match self.style.as_str() {
            "bars" | "minimal_bars" | "neon_bars" | "neon_glow" => "frosted_pillars",
            "led_matrix" | "mirror_bars" | "mirror_dots" => "mirrored_strings",
            "floating_bars" => "mirror_lake",
            "wave" | "aurora_wave" => "silk_horizon",
            "breathing_halo" | "aurora_tide" => "aurora_curtain",
            "twin_ribbons" => "liquid_timeline",
            "dune_particles" => "acoustic_contours",
            "mirror_ribbon" => "symphony_wings",
            style => style,
        }
    }
}

/// 载体 A · 桌面歌词栏配置（悬浮置顶 / 桌面背景层双层级同构引擎）。
/// 纯歌词展示，不包含任何音乐播放控制按钮。
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct DesktopLyrics {
    /// 优先保存物理显示器路径，旧配置或空值使用主屏。
    #[serde(skip_serializing_if = "String::is_empty")]
    pub display: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub mirror: bool,
    pub enabled: bool,
    pub layer: String,
    pub style: String,
    pub render_mode: String,
    pub show_translation: bool,
    pub align: String,
    pub font_size: u32,
    pub opacity: f32,
    pub anchor: String,
    pub width_mode: String,
    pub position: Option<[f32; 2]>,
    pub size: Option<[f32; 2]>,
    pub drag_unlocked: bool,
    pub click_through: bool,
    pub hover_dodge: bool,
    pub offset_ms: i32,
    pub theme_mode: String,
    pub lit_color_rgb: Option<[u8; 3]>,
    pub dim_color_rgb: Option<[u8; 3]>,
    pub pause_fullscreen: bool,
    pub battery_saver: bool,
}

impl Default for DesktopLyrics {
    fn default() -> Self {
        Self {
            display: String::new(),
            mirror: false,
            enabled: false,
            layer: "floating".into(),
            style: "fluid".into(),
            render_mode: "yrc".into(),
            show_translation: true,
            align: "left".into(),
            font_size: 23,
            opacity: 1.0,
            anchor: "center".into(),
            width_mode: "standard".into(),
            position: None,
            size: None,
            drag_unlocked: false,
            click_through: false,
            hover_dodge: false,
            offset_ms: 0,
            theme_mode: "auto".into(),
            lit_color_rgb: None,
            dim_color_rgb: None,
            pause_fullscreen: true,
            battery_saver: true,
        }
    }
}

impl DesktopLyrics {
    pub const STYLES: [&'static str; 7] = [
        "dual",
        "focus",
        "fluid",
        "kinetic",
        "editorial",
        "vinyl_ribbon",
        "cinema",
    ];
    pub const CORE_STYLES: [&'static str; 3] = ["dual", "focus", "fluid"];
    pub const LAYERS: [&'static str; 2] = ["floating", "background"];
    pub const RENDER_MODES: [&'static str; 2] = ["yrc", "lrc"];
    pub const ALIGNS: [&'static str; 3] = ["left", "center", "right"];
    pub const ANCHORS: [&'static str; 4] = ["floating", "above_taskbar", "screen_bottom", "center"];
    pub const WIDTH_MODES: [&'static str; 3] = ["standard", "half", "full"];
    pub const THEME_MODES: [&'static str; 3] = ["auto", "dark", "light"];

    pub fn is_floating_anchor(&self) -> bool {
        self.anchor == "floating"
    }

    pub fn is_floating_layer(&self) -> bool {
        self.layer == "floating"
    }

    pub fn can_edit_layout(&self) -> bool {
        self.drag_unlocked && self.anchor == "floating" && self.width_mode == "standard"
    }

    /// 一键恢复默认布局：仅重置位置、尺寸、锚点与宽度，保留用户已选样式、字号与译文偏好。
    pub fn reset_default_layout(&mut self) {
        let defaults = Self::default();
        self.position = defaults.position;
        self.size = defaults.size;
        self.display.clear();
        self.anchor = defaults.anchor;
        self.width_mode = defaults.width_mode;
    }

    pub fn validate(&self) -> ConfigResult<()> {
        for (field, value, choices) in [
            ("layer", &self.layer, &Self::LAYERS[..]),
            ("style", &self.style, &Self::STYLES[..]),
            ("render_mode", &self.render_mode, &Self::RENDER_MODES[..]),
            ("align", &self.align, &Self::ALIGNS[..]),
            ("anchor", &self.anchor, &Self::ANCHORS[..]),
            ("width_mode", &self.width_mode, &Self::WIDTH_MODES[..]),
            ("theme_mode", &self.theme_mode, &Self::THEME_MODES[..]),
        ] {
            if !choices.contains(&value.as_str()) {
                return Err(format!("Invalid value for lyrics.{field}: {value}").into());
            }
        }
        if !(16..=38).contains(&self.font_size) {
            return Err("Invalid value for lyrics.font_size: expected 16..=38".into());
        }
        if !self.opacity.is_finite() || !(0.25..=1.0).contains(&self.opacity) {
            return Err("Invalid value for lyrics.opacity: expected 0.25..=1.0".into());
        }
        if !(-10_000..=10_000).contains(&self.offset_ms) {
            return Err("Invalid value for lyrics.offset_ms: expected -10000..=10000".into());
        }
        if self
            .position
            .is_some_and(|pos| pos.into_iter().any(|c| !c.is_finite()))
        {
            return Err("Invalid value for lyrics.position".into());
        }
        if self.size.is_some_and(|[w, h]| {
            !w.is_finite() || !h.is_finite() || !(190.0..=3840.0).contains(&w) || !(68.0..=2160.0).contains(&h)
        }) {
            return Err(
                "Invalid value for lyrics.size: expected width 190..=3840 and height 68..=2160"
                    .into(),
            );
        }
        Ok(())
    }
}

pub const MAX_SPECTRUM_BARS: u32 = 256;

impl Default for Visualizer {
    fn default() -> Self {
        Self {
            enabled: true,
            source: "system".into(),
            response: "balanced".into(),
            display: "island".into(),
            pause_fullscreen: true,
            battery_saver: true,
            live_preview: true,
            mount: "desktop_workerw".into(),
            style: "aurora_curtain".into(),
            palette: "original".into(),
            anchor: "floating".into(),
            size_mode: SpectrumSizeMode::Standard,
            height_px: 190.0,
            sensitivity: 1.25,
            damping_decay: 0.11,
            presence_scale: 1.0,
            edge_feather_ratio: 0.14,
            opacity: 0.92,
            idle_breathing: true,
            bar_count: 48,
            sync_album_color: true,
            position: None,
            size: None,
            drag_unlocked: false,
            topmost: false,
            flipped: false,
            color_rgb: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Audio {
    pub hotkey_cycle_output: String,
    pub hotkey_cycle_input: String,
    pub hidden_devices: Vec<String>,
    pub aliases: BTreeMap<String, AudioAlias>,
}
impl Default for Audio {
    fn default() -> Self {
        Self {
            hotkey_cycle_output: "Alt+1".into(),
            hotkey_cycle_input: "Alt+2".into(),
            hidden_devices: vec!["NVIDIA High Definition Audio".into()],
            aliases: Default::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Devices {
    pub enabled: bool,
    pub poll_interval_secs: u32,
    pub low_battery_threshold: u32,
    pub show_offline_devices: bool,
    pub show_earbuds_detail: bool,
    /// 用户自定义无线外设显示顺序（按设备 ID 排列，未列出的设备保持原有顺序排在后面）。
    pub device_order: Vec<String>,
}
impl Default for Devices {
    fn default() -> Self {
        Self {
            show_offline_devices: true,
            show_earbuds_detail: true,
            enabled: true,
            poll_interval_secs: 240,
            low_battery_threshold: 20,
            device_order: Vec::new(),
        }
    }
}

impl Devices {
    /// 按用户自定义顺序对无线外设列表稳定排序。
    pub fn sort_devices(&self, devices: &mut [crate::event::WirelessDevice]) {
        sort_wireless_devices_by_order(devices, &self.device_order);
    }
}

/// 按指定的设备 ID 顺序对无线外设列表稳定排序；未命中的设备保持相对顺序排在后面。
pub fn sort_wireless_devices_by_order(
    devices: &mut [crate::event::WirelessDevice],
    order: &[String],
) {
    if order.is_empty() {
        return;
    }
    devices.sort_by_key(|device| {
        order
            .iter()
            .position(|id| id == &device.id)
            .unwrap_or(usize::MAX)
    });
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Mail {
    pub enabled: bool,
    pub otp_only_notify: bool,
    pub otp_auto_hide_secs: u32,
    pub poll_interval_secs: u32,
    pub sync_actions: bool,
    /// 是否同时扫描垃圾箱（Junk/Spam）中的验证码邮件
    pub scan_junk: bool,
    /// 在灵动岛一键复制验证码后是否自动将该邮件标记为已读
    pub otp_auto_mark_seen: bool,
    /// 忽略的发件人关键词（不触发验证码弹窗，大小写不敏感子串匹配）
    pub ignored_senders: Vec<String>,
    /// 自定义补充验证码提示关键词（叠加到内置规则中）
    pub custom_otp_keywords: Vec<String>,
    pub accounts: Vec<MailAccount>,
}
impl Default for Mail {
    fn default() -> Self {
        Self {
            enabled: false,
            otp_only_notify: true,
            otp_auto_hide_secs: 60,
            poll_interval_secs: 60,
            sync_actions: false,
            scan_junk: false,
            otp_auto_mark_seen: true,
            ignored_senders: Default::default(),
            custom_otp_keywords: Default::default(),
            accounts: Default::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Quota {
    pub enabled: bool,
    pub poll_interval_secs: u32,
    pub providers: Vec<QuotaSource>,
    pub show_remaining: bool,
    pub auto_local_claude: bool,
    pub auto_local_codex: bool,
    pub auto_local_gemini: bool,
    pub auto_local_antigravity: bool,
}
impl Default for Quota {
    fn default() -> Self {
        Self {
            show_remaining: true,
            auto_local_claude: false,
            auto_local_codex: false,
            auto_local_gemini: false,
            auto_local_antigravity: false,
            enabled: false,
            poll_interval_secs: 300,
            providers: Default::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Weather {
    pub enabled: bool,
    pub show_in_island: bool,
    pub city: String,
    pub city_admin1: String,
    pub city_country: String,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub timezone: String,
    pub location_mode: String,
    pub refresh_interval_mins: u32,
    pub enable_aqi: bool,
    pub temp_unit: String,
    pub wind_unit: String,
}

impl Weather {
    pub fn uses_fahrenheit(&self) -> bool {
        self.temp_unit.eq_ignore_ascii_case("fahrenheit")
    }

    pub fn uses_kmh(&self) -> bool {
        self.wind_unit.eq_ignore_ascii_case("kmh")
    }

    pub fn is_auto_ip(&self) -> bool {
        self.location_mode.eq_ignore_ascii_case("auto_ip")
    }

    pub fn region_label(&self) -> String {
        let mut parts = Vec::with_capacity(2);
        let admin1 = self.city_admin1.trim();
        if !admin1.is_empty() {
            parts.push(admin1);
        }
        let country = self.city_country.trim();
        if !country.is_empty() {
            parts.push(country);
        }
        parts.join(" · ")
    }
}

impl Default for Weather {
    fn default() -> Self {
        Self {
            enabled: true,
            show_in_island: true,
            city: "深圳".into(),
            city_admin1: "广东省".into(),
            city_country: "中国".into(),
            latitude: Some(22.5431),
            longitude: Some(114.0579),
            timezone: "Asia/Shanghai".into(),
            location_mode: "manual".into(),
            refresh_interval_mins: 30,
            enable_aqi: true,
            temp_unit: "celsius".into(),
            wind_unit: "beaufort".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Clipboard {
    pub enabled: bool,
}

impl Default for Clipboard {
    fn default() -> Self {
        Self { enabled: true }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RecentFiles {
    pub enabled: bool,
    pub max_items: u32,
}

impl Default for RecentFiles {
    fn default() -> Self {
        Self { enabled: true, max_items: 6 }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Plugins {
    /// 只允许声明能力的 Sidecar 绑定人格，不公开用户填写的任何文本。
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub share_persona_binding: bool,
    pub enabled: bool,
    pub pipe_server: bool,
    pub disabled_packs: Vec<String>,
    pub theme_pack: Option<String>,
    pub native_enabled: bool,
    pub native_library: Option<PathBuf>,
    pub wnp_enabled: bool,
    pub wnp_port: u16,
}
impl Default for Plugins {
    fn default() -> Self {
        Self {
            share_persona_binding: false,
            enabled: true,
            pipe_server: true,
            disabled_packs: Vec::new(),
            theme_pack: None,
            native_enabled: false,
            native_library: None,
            wnp_enabled: true,
            wnp_port: 8974,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Wallpaper {
    pub enabled: bool,
    pub we_workshop_dir: Option<PathBuf>,
    pub native_dir: Option<PathBuf>,
    pub auto_mute_on_music: bool,
    pub auto_theme_from_wallpaper: bool,
    pub theme_override: Option<bool>,
    pub last_wallpaper_id: Option<String>,
}
impl Default for Wallpaper {
    fn default() -> Self {
        Self {
            enabled: true,
            we_workshop_dir: None,
            native_dir: None,
            auto_mute_on_music: true,
            auto_theme_from_wallpaper: true,
            theme_override: None,
            last_wallpaper_id: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AudioAlias {
    pub label: String,
    pub icon: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MailAccount {
    pub label: String,
    pub username: String,
    pub host: String,
    pub port: u16,
    pub credential: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub use_proxy: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct QuotaSource {
    pub provider: String,
    pub account_label: String,
    pub endpoint: Option<String>,
    pub credential: Option<String>,
    pub accent_rgb: Option<[u8; 3]>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Dock {
    pub enabled: bool,
    #[serde(default)]
    pub bar_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bars: Vec<DockBarConfig>,
}

impl Default for Dock {
    fn default() -> Self {
        Self {
            enabled: true,
            bar_ids: vec!["main".into()],
            bars: vec![DockBarConfig {
                hide_mode: DockHideMode::AutoHide,
                edge_hint: true,
                containers: vec![DockContainerConfig {
                    material: DockMaterial::ModularPills,
                    glass: 0.7,
                    spacing: 6.0,
                    border: 1.0,
                    reflection: false,
                    items: vec![
                        DockItemConfig::App {
                            target: "explorer.exe".into(),
                            label: "文件资源管理器".into(),
                        },
                        DockItemConfig::App {
                            target: "shell:MyComputerFolder".into(),
                            label: "我的电脑".into(),
                        },
                        DockItemConfig::App {
                            target: "shell:RecycleBinFolder".into(),
                            label: "回收站".into(),
                        },
                    ],
                    ..Default::default()
                }],
                ..Default::default()
            }],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct DockPlacement {
    pub edge: DockEdge,
    pub align: f32,
    pub position: Option<[f32; 2]>,
    pub offset: f32,
    pub icon_size: f32,
}

impl Default for DockPlacement {
    fn default() -> Self {
        Self::from(&DockBarConfig::default())
    }
}

impl From<&DockBarConfig> for DockPlacement {
    fn from(bar: &DockBarConfig) -> Self {
        Self { edge: bar.edge, align: bar.edge_align, position: bar.position,
            offset: bar.offset, icon_size: bar.icon_size }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct DockBarConfig {
    /// 贴边时由 Shell 管理工作区，旧配置不改变桌面布局。
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub reserve_work_area: bool,
    #[serde(default = "default_true")]
    pub click_through_gaps: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub fallback_primary: bool,
    /// 仅保存几何参数，切换场景不得覆盖应用列表或显示器绑定。
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub placements: Vec<DockPlacement>,
    pub id: String,
    pub monitor: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monitor_device_id: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub edge_hint: bool,
    #[serde(default)]
    pub edge_hint_style: DockEdgeHintStyle,
    #[serde(default)]
    pub edge_hint_color: DockEdgeHintColor,
    #[serde(default = "default_edge_hint_length")]
    pub edge_hint_length: f32,
    #[serde(default = "default_edge_hint_thickness")]
    pub edge_hint_thickness: f32,
    #[serde(default = "default_edge_hint_offset")]
    pub edge_hint_offset: f32,
    #[serde(default = "default_edge_hint_idle_opacity")]
    pub edge_hint_idle_opacity: f32,
    pub edge: DockEdge,
    /// Normalized alignment along the docked edge: 0.0 (top/left) ..= 1.0 (bottom/right).
    #[serde(default = "default_half")]
    pub edge_align: f32,
    pub hide_mode: DockHideMode,
    pub auto_hide_speed: DockAutoHideSpeed,
    #[serde(default = "default_true")]
    pub hide_on_maximized: bool,
    #[serde(default)]
    pub show_labels: bool,
    /// 悬浮提示独立于图标下方常驻的文件名，不占用图标布局空间。
    #[serde(default = "default_true")]
    pub show_hover_name: bool,
    /// Floating top-left coordinates relative to the monitor, in DIPs.
    /// `None` centers the floating dock on the monitor work area.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<[f32; 2]>,
    pub offset: f32,
    pub icon_size: f32,
    pub magnification: f32,
    /// 可选桌面联动配置：启用后将用户桌面/公共桌面的新增或全部快捷方式与文件动态映射到该 Dock。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop_sync: Option<DockDesktopSyncConfig>,
    pub containers: Vec<DockContainerConfig>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DockDesktopSyncMode {
    /// 新增收件箱（默认）：仅显示启用基线之后桌面新增的快捷方式/文件
    #[default]
    Inbox,
    /// 实时镜像：完整同步桌面当前全部有效快捷方式/文件
    Mirror,
}

fn default_desktop_sync_max_items() -> u32 {
    16
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct DockDesktopSyncConfig {
    pub enabled: bool,
    pub mode: DockDesktopSyncMode,
    /// 是否同时监听公共桌面（C:\Users\Public\Desktop）
    #[serde(default = "default_true")]
    pub include_public_desktop: bool,
    /// 最大展示动态图标数（1..=24，默认 16）；超出时末尾附带 FolderStack 兜底
    #[serde(default = "default_desktop_sync_max_items")]
    pub max_items: u32,
}

impl Default for DockDesktopSyncConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: DockDesktopSyncMode::Inbox,
            include_public_desktop: true,
            max_items: default_desktop_sync_max_items(),
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DockAutoHideSpeed {
    UltraFast,
    #[default]
    VeryFast,
    Fast,
    Normal,
    Slow,
}

impl Default for DockBarConfig {
    fn default() -> Self {
        Self {
            reserve_work_area: false,
            click_through_gaps: true,
            locked: false,
            fallback_primary: false,
            placements: Vec::new(),
            id: "main".into(),
            monitor: "primary".into(),
            monitor_device_id: None,
            edge_hint: true,
            edge_hint_style: DockEdgeHintStyle::default(),
            edge_hint_color: DockEdgeHintColor::default(),
            edge_hint_length: default_edge_hint_length(),
            edge_hint_thickness: default_edge_hint_thickness(),
            edge_hint_offset: default_edge_hint_offset(),
            edge_hint_idle_opacity: default_edge_hint_idle_opacity(),
            edge: DockEdge::Floating,
            edge_align: 0.5,
            hide_mode: DockHideMode::AlwaysVisible,
            auto_hide_speed: DockAutoHideSpeed::default(),
            hide_on_maximized: true,
            show_labels: false,
            show_hover_name: true,
            position: None,
            offset: 8.0,
            icon_size: 40.0,
            magnification: 1.45,
            desktop_sync: None,
            containers: vec![DockContainerConfig::default()],
        }
    }
}

/// 将任意旧版或新版材质名归一化为 7 套物理材质标准 ID（与 widgets-studio 原型 1:1 一致）。
pub fn normalize_surface_material_key(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "glass" | "liquid" | "liquid_glass" | "apple_glass" | "prism_glass" | "multi_grid" => {
            "liquid_glass"
        }
        "acrylic" | "fluent_acrylic" | "win11_acrylic" => "acrylic",
        "mica" | "solid" | "frosted_island" | "modular_pills" => "mica",
        "metal" => "metal",
        "paper" => "paper",
        "obsidian" => "obsidian",
        "borderless" | "clear" | "transparent" | "ambient_aura" => "borderless",
        _ => "liquid_glass",
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DockMaterial {
    /// 跟随全局主题物理材质（DesktopAesthetics.unified_material）。
    Follow,
    Transparent,
    AppleGlass,
    #[default]
    ModularPills,
    #[serde(alias = "floating_shelf")]
    FrostedIsland,
    PrismGlass,
    AmbientAura,
    MultiGrid,
    LiquidGlass,
    Acrylic,
    Mica,
    Metal,
    Paper,
    Obsidian,
    Borderless,
}

impl DockMaterial {
    /// 旧预设保留序列化名称和布局语义，在材质选择器中映射到最接近的标准材质。
    pub fn surface(self) -> Self {
        match self {
            Self::AppleGlass | Self::PrismGlass | Self::MultiGrid => Self::LiquidGlass,
            Self::FrostedIsland | Self::ModularPills => Self::Mica,
            Self::AmbientAura => Self::Borderless,
            other => other,
        }
    }

    /// 解析为统一物理材质内核使用的标准材质 ID；`Transparent` 返回 `None`（不绘制底面）。
    pub fn resolve_surface_key(self, unified_material: &str) -> Option<&'static str> {
        match self {
            Self::Transparent => None,
            Self::Follow => Some(normalize_surface_material_key(unified_material)),
            Self::LiquidGlass | Self::AppleGlass | Self::PrismGlass | Self::MultiGrid => {
                Some("liquid_glass")
            }
            Self::Acrylic => Some("acrylic"),
            Self::Mica | Self::FrostedIsland | Self::ModularPills => Some("mica"),
            Self::Metal => Some("metal"),
            Self::Paper => Some("paper"),
            Self::Obsidian => Some("obsidian"),
            Self::Borderless | Self::AmbientAura => Some("borderless"),
        }
    }
}

/// 每种 Dock 边缘提示样式的默认几何与透明度预设。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DockEdgeHintPreset {
    pub length: f32,
    pub thickness: f32,
    pub offset: f32,
    pub idle_opacity: f32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DockEdgeHintStyle {
    /// 1. 液态棱镜胶囊（默认）
    #[default]
    #[serde(alias = "pill")]
    Capsule,
    /// 2. 极光微光带
    #[serde(alias = "glow")]
    Aurora,
    /// 3. 呼吸光点阵
    Dots,
    /// 4. 月牙磁吸耳翼
    #[serde(alias = "notch")]
    Crescent,
    /// 5. 棱镜流光针
    Needle,
    /// 6. 自适应反色细轨
    Hairline,
}

impl DockEdgeHintStyle {
    /// 返回与视觉设计稿一致的默认长度、厚度、贴边距离与常态透明度。
    pub const fn preset(self) -> DockEdgeHintPreset {
        match self {
            Self::Capsule => DockEdgeHintPreset {
                length: 72.0,
                thickness: 4.0,
                offset: 5.0,
                idle_opacity: 0.35,
            },
            Self::Aurora => DockEdgeHintPreset {
                length: 148.0,
                thickness: 3.0,
                offset: 0.0,
                idle_opacity: 0.25,
            },
            Self::Dots => DockEdgeHintPreset {
                length: 68.0,
                thickness: 4.0,
                offset: 6.0,
                idle_opacity: 0.35,
            },
            Self::Crescent => DockEdgeHintPreset {
                length: 68.0,
                thickness: 4.5,
                offset: 0.0,
                idle_opacity: 0.38,
            },
            Self::Needle => DockEdgeHintPreset {
                length: 112.0,
                thickness: 2.0,
                offset: 4.0,
                idle_opacity: 0.32,
            },
            Self::Hairline => DockEdgeHintPreset {
                length: 56.0,
                thickness: 2.5,
                offset: 5.0,
                idle_opacity: 0.42,
            },
        }
    }
}

/// Dock 边缘提示主题色 / 光效色。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DockEdgeHintColor {
    /// 自动冷白（默认，根据明暗主题自动适配对比度）
    #[default]
    White,
    /// 极光青蓝
    Cyan,
    /// 琥珀暖金
    Amber,
    /// 虹彩紫粉
    Prism,
}

fn default_edge_hint_length() -> f32 {
    DockEdgeHintStyle::Capsule.preset().length
}

fn default_edge_hint_thickness() -> f32 {
    DockEdgeHintStyle::Capsule.preset().thickness
}

fn default_edge_hint_offset() -> f32 {
    DockEdgeHintStyle::Capsule.preset().offset
}

fn default_edge_hint_idle_opacity() -> f32 {
    DockEdgeHintStyle::Capsule.preset().idle_opacity
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct DockContainerConfig {
    pub id: String,
    #[serde(default)]
    pub material: DockMaterial,
    pub opacity: f32,
    /// Blend strength of the glass tint over the theme surface, from 0 to 1.
    pub glass: f32,
    pub corner_radius: f32,
    pub border: f32,
    pub spacing: f32,
    #[serde(default = "default_true")]
    pub reflection: bool,
    #[serde(default)]
    pub slot_count: Option<u32>,
    #[serde(default)]
    pub columns: Option<u32>,
    #[serde(default = "default_one")]
    pub rows: u32,
    pub tint_rgb: Option<[u8; 3]>,
    pub border_rgb: Option<[u8; 3]>,
    pub ink_rgb: Option<[u8; 3]>,
    /// 为第三方应用图标自动包裹统一圆角玻璃底板（Squircle Glass Badge）。
    #[serde(default)]
    pub icon_glass_badge: bool,
    /// 允许此 Dock 容器使用 Windows 合成器级实时背景毛玻璃。
    #[serde(default = "default_true")]
    pub real_backdrop_blur: bool,
    pub items: Vec<DockItemConfig>,
}

fn default_true() -> bool {
    true
}

fn default_half() -> f32 {
    0.5
}

fn default_one() -> u32 {
    1
}

impl Default for DockContainerConfig {
    fn default() -> Self {
        Self {
            id: "apps".into(),
            material: DockMaterial::ModularPills,
            opacity: 0.0,
            glass: 0.7,
            corner_radius: 22.0,
            border: 1.0,
            spacing: 8.0,
            reflection: true,
            slot_count: None,
            columns: None,
            rows: default_one(),
            tint_rgb: None,
            border_rgb: None,
            ink_rgb: None,
            icon_glass_badge: false,
            real_backdrop_blur: true,
            items: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum DockItemConfig {
    App {
        target: String,
        #[serde(default)]
        label: String,
    },
    Widget {
        kind: DockWidgetKind,
        #[serde(default)]
        path: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DockWidgetKind {
    MiniAudio,
    MiniSpectrum,
    FolderStack,
    SystemPerf,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DockHideMode {
    #[default]
    #[serde(alias = "appbar")]
    AlwaysVisible,
    AutoHide,
    AlwaysHide,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DockEdge {
    #[default]
    Bottom,
    Top,
    Left,
    Right,
    Floating,
}

impl Dock {
    fn validate(&self) -> ConfigResult<()> {
        use std::collections::HashSet;

        let mut ids = HashSet::new();
        if self
            .bar_ids
            .iter()
            .any(|id| id.trim().is_empty() || !ids.insert(id))
        {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid dock bar_ids").into());
        }
        Self::validate_bars(&self.bars)
    }

    fn validate_bars(bars: &[DockBarConfig]) -> ConfigResult<()> {
        use std::collections::HashSet;

        let invalid = |field: &str| {
            io::Error::new(io::ErrorKind::InvalidData, format!("invalid dock {field}"))
        };
        let mut ids = HashSet::new();
        for bar in bars {
            if bar.id.trim().is_empty() || !ids.insert(&bar.id) || bar.monitor.trim().is_empty() {
                return Err(invalid("bar id or monitor").into());
            }
            if bar.monitor_device_id.as_deref().is_some_and(|id| id.trim().is_empty()) {
                return Err(invalid("bar monitor_device_id").into());
            }
            if !(24.0..=80.0).contains(&bar.icon_size)
                || !(1.0..=2.0).contains(&bar.magnification)
                || !(0.0..=96.0).contains(&bar.offset)
                || !(0.0..=1.0).contains(&bar.edge_align)
                || !(40.0..=180.0).contains(&bar.edge_hint_length)
                || !(1.5..=8.0).contains(&bar.edge_hint_thickness)
                || !(0.0..=12.0).contains(&bar.edge_hint_offset)
                || !(0.05..=0.80).contains(&bar.edge_hint_idle_opacity)
                || bar.position.is_some_and(|position| {
                    position
                        .iter()
                        .any(|coord| !(-16384.0..=16384.0).contains(coord))
                })
            {
                return Err(invalid("bar geometry or hide mode").into());
            }
            if bar.placements.len() > 3 || bar.placements.iter().any(|layout| {
                !(0.0..=1.0).contains(&layout.align)
                    || !(0.0..=96.0).contains(&layout.offset)
                    || !(24.0..=80.0).contains(&layout.icon_size)
                    || layout.position.is_some_and(|p| p.iter().any(|x| !(-16384.0..=16384.0).contains(x)))
            }) {
                return Err(invalid("dock placements").into());
            }
            if let Some(sync) = &bar.desktop_sync
                && !(1..=24).contains(&sync.max_items)
            {
                return Err(invalid("desktop_sync max_items").into());
            }
            let mut containers = HashSet::new();
            for container in &bar.containers {
                if container.id.trim().is_empty()
                    || !containers.insert(&container.id)
                    || !(0.0..=1.0).contains(&container.opacity)
                    || !(0.0..=1.0).contains(&container.glass)
                    || !(0.0..=48.0).contains(&container.corner_radius)
                    || !(0.0..=4.0).contains(&container.border)
                    || !(0.0..=32.0).contains(&container.spacing)
                    || !(1..=12).contains(&container.rows)
                    || container
                        .columns
                        .is_some_and(|cols| !(1..=24).contains(&cols))
                    || container
                        .slot_count
                        .is_some_and(|slots| !(1..=24).contains(&slots))
                {
                    return Err(invalid("container id or appearance").into());
                }
                for item in &container.items {
                    match item {
                        DockItemConfig::App { target, .. } if target.trim().is_empty() => {
                            return Err(invalid("app target").into());
                        }
                        DockItemConfig::Widget {
                            kind: DockWidgetKind::FolderStack,
                            path: Some(path),
                        } if path.trim().is_empty() => {
                            return Err(invalid("folder stack path").into());
                        }
                        _ => {}
                    }
                }
            }
        }
        Ok(())
    }

    /// Returns whether a new pin was added. The caller persists it through AppConfig.
    pub fn pin(&mut self, bar: &str, container: &str, target: String) -> bool {
        self.bars
            .iter_mut()
            .find(|entry| entry.id == bar)
            .and_then(|bar| {
                bar.containers
                    .iter_mut()
                    .find(|entry| entry.id == container)
            })
            .is_some_and(|container| container.pin(target))
    }
}

impl DockContainerConfig {
    pub fn pin(&mut self, target: String) -> bool {
        self.pin_with_label(target, String::new())
    }

    pub fn pin_with_label(&mut self, target: String, label: String) -> bool {
        if target.trim().is_empty() || self.items.iter().any(|item| matches!(item,
            DockItemConfig::App { target: existing, .. } if existing.eq_ignore_ascii_case(&target)
        )) {
            return false;
        }
        self.items.push(DockItemConfig::App { target, label });
        true
    }
}

impl AppConfig {
    /// 将旧版物理存储路径封装在宿主内部，聊天与插件不需要读取气泡配置。
    pub fn personas(&self) -> &crate::persona::Library {
        &self.island.bubble_ai.personas
    }

    pub fn personas_mut(&mut self) -> &mut crate::persona::Library {
        &mut self.island.bubble_ai.personas
    }


    pub fn data_dir() -> PathBuf {
        if let Some(root) = std::env::var_os("LUMI_DATA_DIR").filter(|value| !value.is_empty())
        {
            return PathBuf::from(root);
        }
        if let Ok(exe) = std::env::current_exe()
            && let Some(exe_dir) = exe.parent()
        {
            if let Some(project_root) = Self::find_project_root(exe_dir) {
                return project_root.join("config");
            }
            return exe_dir.join("config");
        }
        PathBuf::from(".").join("config")
    }

    pub fn download_dir() -> PathBuf {
        crate::storage_paths::resolved_current_paths().download
    }

    pub fn cache_dir() -> PathBuf {
        crate::storage_paths::resolved_current_paths().cache
    }

    pub fn models_dir() -> PathBuf {
        crate::storage_paths::resolved_current_paths().models
    }

    pub fn resolved_storage_paths(&self) -> crate::storage_paths::ResolvedStoragePaths {
        crate::storage_paths::resolve_storage_paths(&Self::data_dir(), &self.storage)
    }

    fn find_project_root(start: &Path) -> Option<PathBuf> {
        let mut current = Some(start);
        for _ in 0..5 {
            let dir = current?;
            if dir.join("Cargo.toml").is_file() {
                return Some(dir.to_path_buf());
            }
            current = dir.parent();
        }
        None
    }

    pub fn path() -> io::Result<PathBuf> {
        Ok(Self::data_dir().join("config.toml"))
    }

    fn is_transient_io_error(error: &io::Error) -> bool {
        error.kind() == io::ErrorKind::PermissionDenied
            || matches!(error.raw_os_error(), Some(5 | 32 | 33))
    }

    /// Windows 下宿主进程与设置中心并发读写配置或安全软件扫描时可能短暂触发共享冲突，做短重试。
    fn read_to_string_retry(path: &Path) -> io::Result<String> {
        let mut attempt = 0;
        loop {
            match fs::read_to_string(path) {
                Ok(contents) => return Ok(contents),
                Err(error) if attempt < 12 && Self::is_transient_io_error(&error) => {
                    attempt += 1;
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                Err(error) => return Err(error),
            }
        }
    }

    pub fn atomic_write(path: &Path, data: &[u8]) -> io::Result<()> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        use std::sync::atomic::{AtomicU64, Ordering};

        static NEXT_WRITE: AtomicU64 = AtomicU64::new(0);
        let (temp, mut file) = loop {
            let sequence = NEXT_WRITE.fetch_add(1, Ordering::Relaxed);
            let temp = path.with_extension(format!("tmp-{}-{sequence}", std::process::id()));
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)
            {
                Ok(file) => break (temp, file),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        };
        let written = file.write_all(data).and_then(|()| file.sync_all());
        drop(file);
        let renamed = written.and_then(|()| {
            // Windows 下宿主进程监听配置并读取时可能短暂占用目标文件，重命名遇到共享冲突时做短重试。
            let mut attempt = 0;
            loop {
                match fs::rename(&temp, path) {
                    Ok(()) => break Ok(()),
                    Err(error) if attempt < 15 && Self::is_transient_io_error(&error) => {
                        attempt += 1;
                        std::thread::sleep(std::time::Duration::from_millis(25));
                    }
                    Err(error) => break Err(error),
                }
            }
        });
        if let Err(error) = renamed {
            let _ = fs::remove_file(temp);
            return Err(error);
        }
        Ok(())
    }

    pub fn initialize(path: &Path) -> ConfigResult<Self> {
        match Self::load(path) {
            Err(error)
                if error
                    .downcast_ref::<io::Error>()
                    .is_some_and(|error| error.kind() == io::ErrorKind::NotFound) =>
            {
                let config = Self::default();
                fs::create_dir_all(
                    path.parent()
                        .filter(|p| !p.as_os_str().is_empty())
                        .unwrap_or(Path::new(".")),
                )?;
                let contents = toml::to_string_pretty(&config)?;
                match fs::OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .open(path)
                {
                    Ok(mut file) => file.write_all(contents.as_bytes())?,
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                        return Self::load(path);
                    }
                    Err(error) => return Err(error.into()),
                }
                config.save(path)?;
                Ok(config)
            }
            result => result,
        }
    }

    pub fn dock_bar_path(config_path: &Path, bar_id: &str) -> PathBuf {
        // Escape bytes outside the portable filename alphabet. Encoding uppercase
        // and '%' also keeps IDs distinct on case-insensitive filesystems.
        use std::fmt::Write as _;

        let reserved = matches!(
            bar_id,
            "con"
                | "prn"
                | "aux"
                | "nul"
                | "com1"
                | "com2"
                | "com3"
                | "com4"
                | "com5"
                | "com6"
                | "com7"
                | "com8"
                | "com9"
                | "lpt1"
                | "lpt2"
                | "lpt3"
                | "lpt4"
                | "lpt5"
                | "lpt6"
                | "lpt7"
                | "lpt8"
                | "lpt9"
        );
        let mut stem = String::new();
        for (index, byte) in bar_id.bytes().enumerate() {
            if (byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_'))
                && !(reserved && index == 0)
            {
                stem.push(char::from(byte));
            } else {
                write!(stem, "%{byte:02x}").unwrap();
            }
        }
        config_path
            .with_file_name("docks")
            .join(format!("{stem}.toml"))
    }

    pub fn save_dock_bar(config_path: &Path, bar: &DockBarConfig) -> ConfigResult<()> {
        let _guard = dock_reset::access(config_path, true)?;
        Self::write_dock_bar(config_path, bar)
    }

    fn write_dock_bar(config_path: &Path, bar: &DockBarConfig) -> ConfigResult<()> {
        Dock::validate_bars(std::slice::from_ref(bar))?;
        let contents = toml::to_string_pretty(bar)?;
        Self::atomic_write(
            &Self::dock_bar_path(config_path, &bar.id),
            contents.as_bytes(),
        )?;
        Ok(())
    }

    fn sync_dock_ids(&mut self) {
        let ids: Vec<_> = self.dock.bars.iter().map(|bar| &bar.id).collect();
        let mut present = ids.iter();
        for id in &mut self.dock.bar_ids {
            // Keep entries for missing files in their list positions.
            if ids.contains(&&*id) {
                id.clone_from(present.next().unwrap());
            }
        }
        self.dock.bar_ids.extend(present.map(|id| (*id).clone()));
    }

    fn save_dock_index(&self, path: &Path) -> ConfigResult<()> {
        let mut index = self.clone();
        index.sync_dock_ids();
        index.dock.bars.clear();
        let contents = toml::to_string_pretty(&index)?;
        Self::atomic_write(path, contents.as_bytes())?;
        Ok(())
    }

    // An add or delete can be the first write after reading a legacy file.
    fn migrate_inline_docks(&self, path: &Path) -> ConfigResult<()> {
        for bar in &self.dock.bars {
            if !Self::dock_bar_path(path, &bar.id).try_exists()? {
                Self::write_dock_bar(path, bar)?;
            }
        }
        Ok(())
    }

    pub fn add_dock_bar(&mut self, config_path: &Path) -> ConfigResult<String> {
        let _guard = dock_reset::access(config_path, true)?;
        let mut number = 2;
        let id = loop {
            let id = format!("dock-{number}");
            if !self.dock.bar_ids.contains(&id)
                && !self.dock.bars.iter().any(|bar| bar.id == id)
                && !Self::dock_bar_path(config_path, &id).try_exists()?
            {
                break id;
            }
            number += 1;
        };
        let bar = DockBarConfig {
            id: id.clone(),
            edge: DockEdge::Floating,
            position: None,
            ..Default::default()
        };
        self.migrate_inline_docks(config_path)?;
        Self::write_dock_bar(config_path, &bar)?;
        let mut next = self.clone();
        next.dock.bar_ids.push(id.clone());
        next.dock.bars.push(bar);
        if let Err(error) = next.save_dock_index(config_path) {
            let _ = fs::remove_file(Self::dock_bar_path(config_path, &id));
            return Err(error);
        }
        next.sync_dock_ids();
        self.dock = next.dock;
        Ok(id)
    }

    /// 返回指定 Dock 栏的桌面联动状态文件（基线快照与忽略列表）路径，独立于 `docks/<id>.toml`。
    pub fn desktop_sync_state_path(config_path: &Path, bar_id: &str) -> PathBuf {
        config_path
            .with_file_name("cache")
            .join("dock_desktop_sync")
            .join(format!("{bar_id}.json"))
    }

    /// 一键新建预设为「右侧贴边 + 自动隐藏 + 桌面新增收件箱」的桌面联动 Dock 栏。
    pub fn add_desktop_sync_dock_bar(&mut self, config_path: &Path) -> ConfigResult<String> {
        let _guard = dock_reset::access(config_path, true)?;
        let mut number = 1;
        let id = loop {
            let id = if number == 1 {
                "desktop-sync".to_owned()
            } else {
                format!("desktop-sync-{number}")
            };
            if !self.dock.bar_ids.contains(&id)
                && !self.dock.bars.iter().any(|bar| bar.id == id)
                && !Self::dock_bar_path(config_path, &id).try_exists()?
            {
                break id;
            }
            number += 1;
        };
        let bar = DockBarConfig {
            id: id.clone(),
            edge: DockEdge::Right,
            hide_mode: DockHideMode::AutoHide,
            edge_hint: true,
            position: None,
            desktop_sync: Some(DockDesktopSyncConfig {
                enabled: true,
                mode: DockDesktopSyncMode::Inbox,
                include_public_desktop: true,
                max_items: default_desktop_sync_max_items(),
            }),
            ..Default::default()
        };
        self.migrate_inline_docks(config_path)?;
        Self::write_dock_bar(config_path, &bar)?;
        let mut next = self.clone();
        next.dock.bar_ids.push(id.clone());
        next.dock.bars.push(bar);
        if let Err(error) = next.save_dock_index(config_path) {
            let _ = fs::remove_file(Self::dock_bar_path(config_path, &id));
            return Err(error);
        }
        next.sync_dock_ids();
        self.dock = next.dock;
        Ok(id)
    }

    /// Deletes all existing dock bar files and resets `self.dock` to `Dock::default()`.
    pub fn delete_dock_bar(&mut self, config_path: &Path, bar_id: &str) -> ConfigResult<bool> {
        let _guard = dock_reset::access(config_path, true)?;
        let mut next = self.clone();
        next.dock.bar_ids.retain(|id| id != bar_id);
        next.dock.bars.retain(|bar| bar.id != bar_id);
        let file = Self::dock_bar_path(config_path, bar_id);
        let deleted = match fs::read(&file) {
            Ok(contents) => Some(contents),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.into()),
        };
        if next.dock == self.dock && deleted.is_none() {
            return Ok(false);
        }
        next.migrate_inline_docks(config_path)?;
        if deleted.is_some() {
            fs::remove_file(&file)?;
        }
        if let Err(error) = next.save_dock_index(config_path) {
            if let Some(contents) = deleted {
                Self::atomic_write(&file, &contents)?;
            }
            return Err(error);
        }
        next.sync_dock_ids();
        self.dock = next.dock;
        Ok(true)
    }

    /// 助手仅改主配置。与普通保存共用写锁，在锁内重新校验预览，绝不回写 Dock 子文件。
    pub fn save_assistant(&self, path: &Path, expected: &Self) -> ConfigResult<()> {
        let _guard = dock_reset::access(path, true)?;
        if Self::load_unlocked(path)? != *expected || self.dock.bars != expected.dock.bars {
            return Err("设置已变化，请重新预览".into());
        }
        self.migrate_inline_docks(path)?;
        self.save_dock_index(path)
    }

    pub fn save(&self, path: &Path) -> ConfigResult<()> {
        let _guard = dock_reset::access(path, true)?;
        self.salary.validate()?;
        self.taskbar.validated_rules()?;
        self.dock.validate()?;
        for bar in &self.dock.bars {
            let existing = Self::read_to_string_retry(&Self::dock_bar_path(path, &bar.id));
            let unchanged = match existing {
                Ok(contents) => {
                    toml::from_str::<DockBarConfig>(&contents).is_ok_and(|current| &current == bar)
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => false,
                Err(error) => return Err(error.into()),
            };
            if !unchanged {
                Self::write_dock_bar(path, bar)?;
            }
        }
        self.save_dock_index(path)
    }

    pub fn load(path: &Path) -> ConfigResult<Self> {
        let _guard = dock_reset::access(path, false)?;
        Self::load_unlocked(path)
    }

    fn load_unlocked(path: &Path) -> ConfigResult<Self> {
        let mut config = Self::parse(&Self::read_to_string_retry(path)?)?;
        let legacy = std::mem::take(&mut config.dock.bars);
        if config.dock.bar_ids.is_empty() {
            config.dock.bar_ids = legacy.iter().map(|bar| bar.id.clone()).collect();
        }
        for id in &config.dock.bar_ids {
            let bar_path = Self::dock_bar_path(path, id);
            match Self::read_to_string_retry(&bar_path) {
                Ok(contents) => {
                    let bar: DockBarConfig = toml::from_str(&contents)?;
                    if &bar.id != id {
                        return Err(
                            format!("Dock bar id does not match {}", bar_path.display()).into()
                        );
                    }
                    config.dock.bars.push(bar);
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    if let Some(bar) = legacy.iter().find(|bar| &bar.id == id) {
                        config.dock.bars.push(bar.clone());
                    }
                }
                Err(error) => return Err(error.into()),
            }
        }
        config.dock.validate()?;
        Ok(config)
    }

    pub fn parse(contents: &str) -> ConfigResult<Self> {
        let mut document: toml::Table = toml::from_str(contents)?;
        // Keep configurations from before the desktop module was removed loadable.
        document.remove("pet");
        document.remove("salary_plugin_migrated");
        let inherit_default_bar = document.get("dock").and_then(toml::Value::as_table)
            .is_some_and(|dock| !dock.contains_key("bars") && !dock.contains_key("bar_ids"));
        let mut config: Self = document.try_into()?;
        config.salary.validate()?;
        config.taskbar.validated_rules()?;
        for (axis, value) in config.island.custom_expanded_size.into_iter().enumerate() {
            let bounds = Island::STANDARD_EXPANDED_SIZE[axis]..=Island::MAX_EXPANDED_SIZE[axis];
            if !bounds.contains(&value) {
                return Err(format!("Invalid value for island.custom_expanded_size: expected {bounds:?}").into());
            }
        }
        config.weather.refresh_interval_mins = config.weather.refresh_interval_mins.clamp(10, 180);
        if inherit_default_bar && config.dock.bars.is_empty() && config.dock.bar_ids.is_empty() {
            config.dock.bars = Dock::default().bars;
        }
        // 兼容旧版主题方案写入的别名，避免已有配置文件无法读取或保存。
        if config.general.settings_theme.as_str() == "auto" { config.general.settings_theme = "system".into() }
        match config.general.settings_accent.as_str() {
            "sky" => config.general.settings_accent = "blue".into(),
            "mint" => config.general.settings_accent = "green".into(),
            _ => {}
        }
        match config.visualizer.style.as_str() {
            "mirrored_wave" => config.visualizer.style = Visualizer::default().style,
            "classic" => config.visualizer.style = "bars".into(),
            "glow" => config.visualizer.style = "neon_glow".into(),
            "mirror" => config.visualizer.style = "mirror_bars".into(),
            _ => {}
        }
        match config.visualizer.palette.as_str() {
            "album" => config.visualizer.palette = "auto".into(),
            "rainbow" => config.visualizer.palette = "prism".into(),
            _ => {}
        }
        if config.visualizer.position.is_some_and(|position| {
            position
                .into_iter()
                .any(|coordinate| !coordinate.is_finite())
        }) {
            return Err("Invalid value for visualizer.position".into());
        }
        if config.visualizer.size.is_some_and(|size| {
            size.into_iter().any(|dimension| !dimension.is_finite() || dimension <= 0.0)
        }) {
            return Err("Invalid value for visualizer.size".into());
        }
        config.dock.validate()?;
        config.lyrics.validate()?;
        // 独立卡片另有三种文字动效，不扩展悬浮栏的七个工具条槽位。
        if !DesktopLyrics::STYLES.contains(&config.widgets.lyrics_widget_style.as_str())
            && !matches!(config.widgets.lyrics_widget_style.as_str(), "typewriter" | "spotlight" | "staircase")
        {
            return Err(format!(
                "Invalid value for widgets.lyrics_widget_style: {}",
                config.widgets.lyrics_widget_style
            )
            .into());
        }
        for (field, value, bounds) in [
            ("companion_device_limit", config.island.companion_device_limit, 1..=4),
            ("hover_dwell_ms", config.island.hover_dwell_ms, 0..=2000),
            (
                "expand_duration_ms",
                config.island.expand_duration_ms,
                80..=1000,
            ),
            ("leave_grace_ms", config.island.leave_grace_ms, 0..=2000),
            ("squeeze_thickness", config.island.squeeze_thickness, 6..=14),
            ("compact_font_size", config.island.compact_font_size, 10..=15),
            ("robot_padding_left", config.island.robot_padding_left, 4..=36),
            ("robot_padding_right", config.island.robot_padding_right, 4..=36),
            (
                "toast_duration_ms",
                config.island.toast_duration_ms,
                500..=10000,
            ),
        ] {
            if !bounds.contains(&value) {
                return Err(
                    format!("Invalid value for island.{field}: expected {bounds:?}").into(),
                );
            }
        }
        for (field, value, choices) in [
            (
                "taskbar.desktop_mode",
                &config.taskbar.desktop_mode,
                &TASKBAR_MATERIAL_MODES[..],
            ),
            (
                "taskbar.maximized_mode",
                &config.taskbar.maximized_mode,
                &TASKBAR_MATERIAL_MODES[..],
            ),
            (
                "island.edge",
                &config.island.edge,
                &["top", "bottom", "left", "right"],
            ),
            ("island.style", &config.island.style, &["pill", "notch"]),
            ("island.squeeze_style", &config.island.squeeze_style, &["auto", "peek", "struggle", "push", "pout"]),
            ("island.entrance_animation", &config.island.entrance_animation,
                &["robot_pull", "peek_slide", "liquid_drop", "spring_pop", "cyber_scan", "portal_warp", "random", "off"]),
            ("island.theme_mode", &config.island.theme_mode, &["auto", "dark", "light"]),
            ("island.font_family", &config.island.font_family, &["auto", "misans", "yahei", "segoe"]),
            (
                "island.app_open_policy",
                &config.island.app_open_policy,
                &["click_only", "demote", "hide"],
            ),
            ("visualizer.response", &config.visualizer.response, &["soft", "balanced", "beat"]),
            (
                "visualizer.mount",
                &config.visualizer.mount,
                &["desktop_workerw", "floating", "embedded_only"],
            ),
            (
                "visualizer.style",
                &config.visualizer.style,
                &[
                    "bars",
                    "neon_glow",
                    "led_matrix",
                    "aurora_wave",
                    "floating_bars",
                    "neon_bars",
                    "wave",
                    "minimal_bars",
                    "breathing_halo",
                    "aurora_tide",
                    "dune_particles",
                    "twin_ribbons",
                    "mirror_bars",
                    "mirror_dots",
                    "mirror_ribbon",
                    "aurora_curtain",
                    "liquid_timeline",
                    "mirror_lake",
                    "silk_horizon",
                    "acoustic_contours",
                    "frosted_pillars",
                    "aurora_mirror",
                    "symphony_wings",
                    "mirrored_strings",
                ],
            ),
            (
                "general.settings_theme",
                &config.general.settings_theme,
                &["system", "light", "dark"],
            ),
            (
                "general.settings_accent",
                &config.general.settings_accent,
                &["violet", "blue", "green", "amber"],
            ),
            (
                "visualizer.palette",
                &config.visualizer.palette,
                &["auto", "ice_aurora", "warm_twilight", "mint_breeze", "violet_mist", "original", "prism"],
            ),
            (
                "visualizer.anchor",
                &config.visualizer.anchor,
                &["floating", "above_taskbar", "screen_bottom"],
            ),
        ] {
            if !choices.contains(&value.as_str()) {
                return Err(format!("Invalid value for {field}").into());
            }
        }
        let visualizer = &config.visualizer;
        if !(60.0..=360.0).contains(&visualizer.height_px)
            || !visualizer.valid_sources()
            || !(0.05..=0.22).contains(&visualizer.damping_decay)
            || !(0.45..=1.35).contains(&visualizer.presence_scale)
            || !(0.5..=2.5).contains(&visualizer.sensitivity)
            || !(0.0..=0.4).contains(&visualizer.edge_feather_ratio)
            || !(0.2..=1.0).contains(&visualizer.opacity)
        {
            return Err("Invalid borderless visualizer settings".into());
        }
        if !(1..=MAX_SPECTRUM_BARS).contains(&config.visualizer.bar_count)
            || config.devices.low_battery_threshold > 100
            || config.devices.poll_interval_secs == 0
            || config.quota.poll_interval_secs == 0
            || config.mail.otp_auto_hide_secs == 0
        {
            return Err("Invalid bar count, threshold, or interval".into());
        }
        Ok(config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_background_image_defaults_omits_empty_and_roundtrips() {
        let defaults = AppConfig::default();
        assert!(defaults.general.settings_background_image.is_empty());
        let serialized_default = toml::to_string(&defaults).unwrap();
        assert!(!serialized_default.contains("settings_background_image"));

        let legacy = AppConfig::parse("[general]\nsettings_theme = 'light'\n").unwrap();
        assert!(legacy.general.settings_background_image.is_empty());

        let mut custom = AppConfig::default();
        custom.general.settings_background_image = r"C:\Users\Demo\Pictures\wall.png".into();
        let serialized = toml::to_string(&custom).unwrap();
        assert!(serialized.contains("settings_background_image"));
        let parsed = AppConfig::parse(&serialized).unwrap();
        assert_eq!(
            parsed.general.settings_background_image,
            custom.general.settings_background_image
        );
    }

    #[test]
    fn taskbar_legacy_defaults_and_validated_rules_roundtrip() {
        let mut config = AppConfig::parse("[taskbar]\ndesktop_mode='blur'\nmaximized_mode='normal'").unwrap();
        assert!(config.taskbar.smart_scenes && !config.taskbar.custom_tint);
        assert_eq!(config.taskbar.window_mode, "inherit");
        config.taskbar.rules = "Code.EXE=blur；DISPLAY2=clear".into();
        config.taskbar.tint_hex = "#FFA020".into();
        config.taskbar.custom_tint = true;
        let saved = toml::to_string(&config).unwrap();
        assert_eq!(AppConfig::parse(&saved).unwrap().taskbar, config.taskbar);
        for invalid in ["file.exe=blur;FILE.EXE=normal", "DISPLAY0=clear", "x.exe=bad", "../foo.exe=clear"] {
            config.taskbar.rules = invalid.into();
            assert!(config.taskbar.validated_rules().is_err());
        }
        assert!(AppConfig::parse("[taskbar]\ntint_hex='not-hex'").is_err());
        assert!(AppConfig::parse("[taskbar]\ntint_opacity=101").is_err());
    }

    #[test]
    fn taskbar_all_material_modes_roundtrip_through_parse() {
        for mode in TASKBAR_MATERIAL_MODES {
            let text = format!("[taskbar]\ndesktop_mode='{mode}'\nmaximized_mode='{mode}'\n");
            let parsed = AppConfig::parse(&text).unwrap_or_else(|e| panic!("mode {mode} failed: {e}"));
            assert_eq!(parsed.taskbar.desktop_mode, mode);
            assert_eq!(parsed.taskbar.maximized_mode, mode);
        }
    }

    #[test]
    fn island_slot_arrangement_persists_and_old_configs_keep_the_default_order() {
        let previous: AppConfig = toml::from_str("[island]\nshow_quota_tab = false").unwrap();
        assert_eq!(previous.island.expanded_slots, IslandPanelSlot::DEFAULT_ORDER);
        assert_eq!(previous.island.expanded_slot_order()[2], IslandPanelSlot::Weather);

        let config = Island {
            expanded_slots: vec![IslandPanelSlot::Mail, IslandPanelSlot::Empty],
            standby_icons: [vec![StandbyIcon::Empty, StandbyIcon::Quota], vec![]],
            ..Default::default()
        };
        let restored: Island = toml::from_str(&toml::to_string(&config).unwrap()).unwrap();
        assert_eq!(restored.expanded_slots, config.expanded_slots);
        assert_eq!(restored.expanded_slot_order()[0], IslandPanelSlot::Mail);
        assert_eq!(restored.standby_icons, config.standby_icons);
    }

    #[test]
    fn foreground_squeeze_is_independent_of_avoidance_and_requires_click_mode() {
        let mut config = AppConfig::parse("[island]\nauto_avoidance = false").unwrap();
        assert!(config.island.foreground_squeeze_enabled());
        config.island.squeeze_enabled = false;
        assert!(!config.island.foreground_squeeze_enabled());

        let encoded = toml::to_string(&config).unwrap();
        let decoded = AppConfig::parse(&encoded).unwrap();
        assert!(!decoded.island.squeeze_enabled);
        config.island.squeeze_enabled = true;
        for policy in ["demote", "hide"] {
            config.island.app_open_policy = policy.into();
            assert!(!config.island.foreground_squeeze_enabled());
        }
    }

    #[test]
    fn round_trip_and_partial_defaults() {
        let config = AppConfig::default();
        assert_eq!(
            AppConfig::parse(&toml::to_string_pretty(&config).unwrap()).unwrap(),
            config
        );
        let partial = AppConfig::parse("[general]\nexclude_from_capture = true").unwrap();
        assert!(partial.general.exclude_from_capture);
        assert_eq!(partial.audio, config.audio);
        let legacy = AppConfig::parse("[island]\nstyle = 'pill'").unwrap();
        assert_eq!(legacy.island.style, "pill");
        assert_eq!(legacy.island.app_open_policy, "click_only");
        assert!(legacy.island.auto_avoidance);
        let disabled = AppConfig::parse("[island]\nauto_avoidance = false").unwrap();
        let serialized = toml::to_string_pretty(&disabled).unwrap();
        assert!(!AppConfig::parse(&serialized).unwrap().island.auto_avoidance);
        assert_eq!(legacy.island.hover_dwell_ms, 100);
        assert_eq!(
            legacy.island.standby_icons,
            [vec![StandbyIcon::AutoDevice], vec![StandbyIcon::AutoDevice]]
        );

        let legacy_slots = AppConfig::parse(
            "[[island.standby_icons]]\nkind = 'quota'\n[[island.standby_icons]]\nkind = 'hidden'\n",
        )
        .unwrap();
        assert_eq!(
            legacy_slots.island.standby_icons,
            [vec![StandbyIcon::Quota], Vec::new()]
        );

        let mut custom = config;
        custom.island.standby_icons = [
            vec![
                StandbyIcon::Quota,
                StandbyIcon::Device { id: "mouse-id".into(), name: "鼠标".into() },
            ],
            Vec::new(),
        ];
        let serialized = toml::to_string_pretty(&custom).unwrap();
        assert_eq!(AppConfig::parse(&serialized).unwrap(), custom);
    }

    #[test]
    fn spectrum_settings_survive_restart() {
        let old = AppConfig::parse("[visualizer]").unwrap().visualizer;
        assert!(!old.topmost && !old.flipped);
        let config = AppConfig::parse(r#"[visualizer]
source = "cloudmusic.exe"
response = "beat"
display = "secondary"
topmost = true
flipped = true
live_preview = false
battery_saver = false
pause_fullscreen = false
"#).unwrap();
        let saved = toml::to_string_pretty(&config).unwrap();
        assert_eq!(AppConfig::parse(&saved).unwrap(), config);
        assert!(AppConfig::parse("[visualizer]\nsource = 'unknown'").is_err());
        let dir = TestConfigDir::new("spectrum-restart");
        let path = dir.0.join("config.toml");
        config.save(&path).unwrap();
        assert_eq!(AppConfig::load(&path).unwrap().visualizer, config.visualizer);
        let mut updated = config;
        updated.visualizer.source = "system".into();
        updated.save(&path).unwrap();
        assert_eq!(AppConfig::load(&path).unwrap().visualizer.source, "system");
    }

    #[test]
    fn spectrum_sources_and_motion_round_trip() {
        let config = AppConfig::parse("[visualizer]\nsource='cloudmusic.exe,spotify.exe'\ndamping_decay=0.22\npresence_scale=1.35").unwrap();
        assert_eq!(AppConfig::parse(&toml::to_string_pretty(&config).unwrap()).unwrap(),config);
        for bad in ["source='system,qqmusic.exe'", "source='spotify.exe,spotify.exe'", "source='unknown,chrome.exe'", "presence_scale=1.36", "damping_decay=0.04"] {
            assert!(AppConfig::parse(&format!("[visualizer]\n{bad}")).is_err());
        }
        assert!(config.visualizer.matches_media_source("cloudmusic.exe"));
        assert!(config.visualizer.matches_media_source("网易云音乐"));
        assert!(config.visualizer.matches_media_source("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"));
        assert!(!config.visualizer.matches_media_source("msedge.exe"));
        assert!(!config.visualizer.matches_media_source("Douyin.exe"));
        assert!(Visualizer::source_matches_app("system", "msedge.exe"));
    }

    #[test]
    fn visualizer_loads_legacy_and_current_styles() {
        let legacy = AppConfig::parse("[visualizer]\nstyle = \"mirrored_wave\"").unwrap();
        assert_eq!(legacy.visualizer, Visualizer::default());
        for style in [
            "bars",
            "neon_glow",
            "neon_bars",
            "led_matrix",
            "aurora_wave",
            "wave",
            "floating_bars",
            "mirror_bars",
            "mirror_dots",
            "mirror_ribbon",
        ].into_iter().chain(Visualizer::SPECTRUM_STYLES) {
            let input = format!(
                "[visualizer]\nstyle = \"{style}\"\nposition = [30.5, 10.0]\ndrag_unlocked = true\ncolor_rgb = [120, 190, 255]"
            );
            let config = AppConfig::parse(&input).unwrap();
            assert_eq!(config.visualizer.style, style);
            assert_eq!(config.visualizer.position, Some([30.5, 10.0]));
            assert!(config.visualizer.drag_unlocked);
            assert_eq!(config.visualizer.color_rgb, Some([120, 190, 255]));
            assert_eq!(
                AppConfig::parse(&toml::to_string_pretty(&config).unwrap()).unwrap(),
                config
            );
        }
        assert!(AppConfig::parse("[visualizer]\nstyle = \"invalid\"").is_err());
        assert!(AppConfig::parse("[visualizer]\nposition = [nan, 0.0]").is_err());
        let custom = AppConfig::parse("[visualizer]\nsize = [540.0, 96.0]").unwrap();
        assert_eq!(custom.visualizer.size, Some([540.0, 96.0]));
        assert_eq!(AppConfig::parse(&toml::to_string_pretty(&custom).unwrap()).unwrap(), custom);
        assert!(AppConfig::parse("[visualizer]\nsize = [0.0, 96.0]").is_err());
    }

    #[test]
    fn borderless_visualizer_round_trips_and_validates_options() {
        let defaults = AppConfig::parse("[visualizer]\nstyle = 'wave'").unwrap().visualizer;
        assert_eq!(defaults.palette, "original");
        assert_eq!(defaults.anchor, "floating");
        assert_eq!(defaults.height_px, 190.0);
        assert_eq!(defaults.sensitivity, 1.25);
        assert_eq!(defaults.edge_feather_ratio, 0.14);
        assert_eq!(defaults.opacity, 0.92);
        assert!(defaults.idle_breathing);

        for style in ["minimal_bars", "breathing_halo", "aurora_tide", "dune_particles", "twin_ribbons"] {
            let input = format!(
                "[visualizer]\nstyle = '{style}'\npalette = 'violet_mist'\nanchor = 'screen_bottom'\nheight_px = 360.0\nsensitivity = 0.5\nedge_feather_ratio = 0.0\nopacity = 0.2\nidle_breathing = false"
            );
            let config = AppConfig::parse(&input).unwrap();
            assert!(config.visualizer.is_borderless());
            assert!(!config.visualizer.idle_breathing);
            assert_eq!(AppConfig::parse(&toml::to_string_pretty(&config).unwrap()).unwrap(), config);
        }
        for invalid in [
            "palette = 'unknown'", "anchor = 'top'", "height_px = 59.0",
            "sensitivity = 2.51", "edge_feather_ratio = 0.41", "opacity = nan",
        ] {
            assert!(AppConfig::parse(&format!("[visualizer]\n{invalid}")).is_err());
        }
    }

    #[test]
    fn legacy_general_uses_system_settings_theme() {
        let config = AppConfig::parse("[general]\nautostart = true").unwrap();
        assert!(config.general.autostart);
        assert!(!config.general.autostart_high_priority);
        let high_prio = AppConfig::parse("[general]\nautostart = true\nautostart_high_priority = true").unwrap();
        assert!(high_prio.general.autostart_high_priority);
        assert_eq!(config.general.settings_theme, "system");
        assert_eq!(config.general.settings_accent, "violet");
        assert!(config.general.settings_animations);
        let appearance = AppConfig::parse("[general]\nsettings_accent = 'green'\nsettings_animations = false").unwrap();
        assert_eq!(appearance.general.settings_accent, "green");
        assert!(!appearance.general.settings_animations);
        assert!(AppConfig::parse("[general]\nsettings_accent = 'other'").is_err());
        for mode in ["system", "light", "dark"] {
            let config = AppConfig::parse(&format!("[general]\nsettings_theme = '{mode}'")).unwrap();
            assert_eq!(config.general.settings_theme, mode);
        }
        assert!(AppConfig::parse("[general]\nsettings_theme = 'other'").is_err());
    }

    #[test]
    fn retired_desktop_module_is_ignored_in_older_configurations() {
        let legacy = "[pet]\nenabled = true\npack = 'pixel_cat'\n[devices]\nenabled = false";
        let config = AppConfig::parse(legacy).unwrap();
        assert!(!config.devices.enabled);
        assert!(!toml::to_string_pretty(&config).unwrap().contains("[pet]"));
        assert!(AppConfig::parse("[typo]\nenabled = true").is_err());
    }

    #[test]
    fn cleared_default_survives_reload_and_keeps_explicit_routes() {
        let mut ai = BubbleAi::default();
        ai.active_profile_mut().api_key = "mock".into();
        ai.routes.live = ai.provider.clone();
        ai.provider.clear();
        let ai: BubbleAi = serde_json::from_str(&serde_json::to_string(&ai).unwrap()).unwrap();
        assert!(ai.for_task(AiTask::Refill).is_err());
        assert!(ai.resolved_api_key().is_none());
        assert!(ai.resolved_base_url().is_empty());
        assert!(ai.resolved_model().is_empty());
        assert!(ai.is_task_configured(AiTask::Live));
    }

    #[test]
    fn ai_routes_and_local_preferences_round_trip() {
        let mut cfg = AppConfig::parse("").unwrap();
        assert!(!cfg.island.companion_preferences.enabled);
        let ai = &mut cfg.island.bubble_ai;
        assert!(!ai.is_task_configured(AiTask::Refill));
        assert!(!ai.is_task_configured(AiTask::Live));
        assert!(!ai.is_task_configured(AiTask::Persona));
        ai.api_key = "legacy-test".into();
        assert!(ai.is_task_configured(AiTask::Refill));
        assert!(ai.is_task_configured(AiTask::Live));
        assert!(ai.is_task_configured(AiTask::Persona));
        let original = ai.pool_identity("skill");
        assert_eq!(ai.for_task(AiTask::Live).unwrap().active_profile().api_key, "legacy-test");
        let other = BUBBLE_AI_PRESETS.iter().find(|p| p.id != ai.provider).unwrap().id;
        ai.routes.refill = other.into();
        assert!(ai.for_task(AiTask::Refill).is_err());
        assert!(!ai.is_task_configured(AiTask::Refill));
        ai.ensure_migrated();
        ai.profiles.entry(other.into()).or_default().api_key = "second-test".into();
        assert!(ai.is_task_configured(AiTask::Refill));
        assert_eq!(ai.for_task(AiTask::Refill).unwrap().active_profile().api_key, "second-test");
        assert_eq!(ai.for_task(AiTask::Persona).unwrap().active_profile().api_key, "legacy-test");
        assert_ne!(ai.pool_identity("skill"), original);
        ai.routes.live = "unknown".into();
        assert!(ai.for_task(AiTask::Live).is_err());
        cfg.island.companion_preferences.enabled = true;
        cfg.island.companion_preferences.personal_minutes.insert("bean".into(), 15);
        assert_eq!(AppConfig::parse(&toml::to_string(&cfg).unwrap()).unwrap(), cfg);
    }

    #[test]
    fn wallpaper_and_companion_settings_round_trip() {
        let mut config = AppConfig::default();
        config.wallpaper.enabled = false;
        config.wallpaper.auto_mute_on_music = false;
        config.wallpaper.auto_theme_from_wallpaper = false;
        config.wallpaper.theme_override = Some(false);
        config.mail.otp_only_notify = false;
        config.devices.poll_interval_secs = 300;
        config.quota.poll_interval_secs = 600;
        let serialized = toml::to_string_pretty(&config).unwrap();
        assert_eq!(AppConfig::parse(&serialized).unwrap(), config);
    }

    #[test]
    fn overview_and_gemini_settings_round_trip() {
        let defaults = AppConfig::parse("").unwrap();
        assert!(defaults.island.show_overview_tab && !defaults.quota.auto_local_gemini);
        assert_eq!(defaults.weather, Weather::default());
        assert_eq!(defaults.recent_files, RecentFiles::default());
        let config = AppConfig::parse(concat!(
            "[island]\nshow_overview_tab = false\n[quota]\nauto_local_gemini = false\n",
            "[weather]\nenabled = false\ncity = '上海'\nrefresh_interval_mins = 200\n",
            "[recent_files]\nenabled = false\nmax_items = 3\n",
        )).unwrap();
        assert_eq!(config.weather.refresh_interval_mins, 180);
        assert_eq!(config.recent_files.max_items, 3);
        assert_eq!(AppConfig::parse(&toml::to_string_pretty(&config).unwrap()).unwrap(), config);
    }

    #[test]
    fn legacy_island_uses_default_timing() {
        let config = AppConfig::parse("[island]\nstyle = 'pill'").unwrap();
        assert_eq!(config.island.expand_duration_ms, 260);
        assert_eq!(config.island.leave_grace_ms, 260);
        assert_eq!(config.island.toast_duration_ms, 2500);
    }

    #[test]
    fn custom_island_size_survives_a_config_round_trip() {
        let mut island = AppConfig::parse("").unwrap().island;
        assert_eq!(island.expanded_dimensions(), [520, 280]);
        island.island_icon_nav = false;
        assert_eq!(island.expanded_dimensions(), [512, 236]);
        let config = AppConfig::parse(
            "[island]\nexpanded_size = 'custom'\ncustom_expanded_size = [800, 370]",
        ).unwrap();
        let dir = TestConfigDir::new("island-size");
        let path = dir.0.join("config.toml");
        config.save(&path).unwrap();
        let reloaded = AppConfig::load(&path).unwrap();
        assert_eq!(reloaded.island.expanded_dimensions(), [800, 370]);
        assert!(AppConfig::parse("[island]\ncustom_expanded_size = [800, 500]").is_err());
    }

    #[test]
    fn salary_defaults_and_custom_settings_round_trip() {
        assert_eq!(AppConfig::parse("").unwrap().salary, Salary::default());
        let config = AppConfig::parse(concat!(
            "[salary]\nmonthly_pay = 12650.50\npaid_days = 21.75\n",
            "work_minutes = 450\nstart_minute = 1320\nunit = 'minute'\nshow_compact = true\n",
        )).unwrap();
        assert_eq!(config.salary.start_label(), "22:00");
        assert_eq!(config.salary.unit, SalaryUnit::Minute);
        let dir = TestConfigDir::new("salary");
        let path = dir.0.join("config.toml");
        config.save(&path).unwrap();
        assert_eq!(AppConfig::load(&path).unwrap().salary, config.salary);
        for invalid in ["monthly_pay = nan", "paid_days = 0", "work_minutes = 0", "start_minute = 1440"] {
            assert!(AppConfig::parse(&format!("[salary]\n{invalid}")).is_err());
        }
    }

    #[test]
    fn validates_island_timing_bounds() {
        for (field, min, max) in [
            ("expand_duration_ms", 80, 1000),
            ("hover_dwell_ms", 0, 2000),
            ("leave_grace_ms", 0, 2000),
            ("toast_duration_ms", 500, 10000),
        ] {
            for (value, valid) in [(min - 1, false), (min, true), (max, true), (max + 1, false)] {
                assert_eq!(
                    AppConfig::parse(&format!("[island]\n{field} = {value}")).is_ok(),
                    valid,
                    "{field} = {value}"
                );
            }
        }
    }

    pub(super) struct TestConfigDir(pub(super) PathBuf);

    impl TestConfigDir {
        pub(super) fn new(test: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("lumi-{test}-{}", std::process::id()));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TestConfigDir {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn dock_files_are_independent() {
        let dir = TestConfigDir::new("dock-files");
        let path = dir.0.join("config.toml");
        let mut config = AppConfig::default();
        config.save(&path).unwrap();
        let second = config.add_dock_bar(&path).unwrap();
        assert_eq!(second, "dock-2");
        let main_path = AppConfig::dock_bar_path(&path, "main");
        let second_path = AppConfig::dock_bar_path(&path, &second);
        assert!(main_path.is_file());
        let untouched = fs::read(&second_path).unwrap();
        let mtime = fs::metadata(&second_path).unwrap().modified().unwrap();
        let index = fs::read(&path).unwrap();
        let index_only: AppConfig = toml::from_str(std::str::from_utf8(&index).unwrap()).unwrap();
        assert_eq!(index_only.dock.bar_ids, ["main", "dock-2"]);
        assert!(index_only.dock.bars.is_empty());

        let main = &mut config.dock.bars[0];
        let target = r"C:\Users\Public\Desktop\Example.lnk".to_owned();
        assert!(main.containers[0].pin(target.clone()));
        assert!(!main.containers[0].pin(target.to_lowercase()));
        main.reserve_work_area = true;
        main.click_through_gaps = false;
        main.show_hover_name = false;
        main.containers[0].slot_count = Some(4);
        AppConfig::save_dock_bar(&path, main).unwrap();
        let loaded = AppConfig::load(&path).unwrap();
        assert_eq!(loaded.dock.bars[0], *main);
        assert_eq!(fs::read(&path).unwrap(), index);
        assert_eq!(fs::read(&second_path).unwrap(), untouched);
        assert_eq!(
            fs::metadata(&second_path).unwrap().modified().unwrap(),
            mtime
        );

        let mut updated = loaded;
        updated.dock.bars[0].icon_size = 58.0;
        // The untouched file must retain even original formatting.
        fs::write(
            &second_path,
            [untouched.as_slice(), b"\n# local comment\n"].concat(),
        )
        .unwrap();
        let untouched = fs::read(&second_path).unwrap();
        let mtime = fs::metadata(&second_path).unwrap().modified().unwrap();
        updated.save(&path).unwrap();
        assert_eq!(AppConfig::load(&path).unwrap(), updated);

        assert!(config.delete_dock_bar(&path, "main").unwrap());
        assert!(!main_path.exists());
        assert_eq!(fs::read(&second_path).unwrap(), untouched);
        assert_eq!(
            fs::metadata(&second_path).unwrap().modified().unwrap(),
            mtime
        );
        assert_eq!(AppConfig::load(&path).unwrap().dock.bar_ids, ["dock-2"]);
        assert!(config.delete_dock_bar(&path, &second).unwrap());
        assert!(AppConfig::load(&path).unwrap().dock.bars.is_empty());
    }

    #[test]
    fn dock_index_keeps_missing_ids_and_save_leaves_unlisted_files() {
        let dir = TestConfigDir::new("dock-index");
        let path = dir.0.join("config.toml");
        let mut config = AppConfig::default();
        config.save(&path).unwrap();
        let orphan = DockBarConfig {
            id: "../main".into(),
            ..Default::default()
        };
        AppConfig::save_dock_bar(&path, &orphan).unwrap();
        let orphan_path = AppConfig::dock_bar_path(&path, &orphan.id);
        assert_ne!(orphan_path, AppConfig::dock_bar_path(&path, "main"));
        assert_eq!(orphan_path.parent(), Some(dir.0.join("docks").as_path()));

        config.dock.bar_ids.insert(0, "missing".into());
        config.save(&path).unwrap();
        let loaded = AppConfig::load(&path).unwrap();
        assert_eq!(loaded.dock.bar_ids, ["missing", "main"]);
        assert_eq!(loaded.dock.bars.len(), 1);
        assert!(orphan_path.is_file());
    }

    #[test]
    fn legacy_inline_docks_load_and_migrate() {
        let dir = TestConfigDir::new("legacy-docks");
        let path = dir.0.join("config.toml");
        let original = "[[dock.bars]]\nid = 'legacy'\n[[dock.bars.containers]]\nopacity = 0.7";
        fs::write(&path, original).unwrap();
        let mut loaded = AppConfig::load(&path).unwrap();
        assert_eq!(loaded.dock.bar_ids, ["legacy"]);
        let bar = &mut loaded.dock.bars[0];
        assert_eq!(bar.containers[0].opacity, 0.7);
        assert!(bar.containers[0].reflection);
        assert_eq!(bar.containers[0].slot_count, None);
        bar.position = Some([45.0, 60.0]);
        AppConfig::save_dock_bar(&path, bar).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        assert_eq!(AppConfig::load(&path).unwrap(), loaded);
        loaded.save(&path).unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains("dock.bars"));
        assert_eq!(AppConfig::load(&path).unwrap(), loaded);
    }

    #[test]
    fn island_motion_preferences_survive_reloading_from_disk() {
        let dir = TestConfigDir::new("island-motion");
        let path = dir.0.join("config.toml");
        let mut config = AppConfig::default();
        config.island.squeeze_style = "push".into();
        config.island.squeeze_thickness = 14;
        config.island.entrance_animation = "portal_warp".into();
        config.island.robot_gestures = false;
        config.save(&path).unwrap();
        assert_eq!(AppConfig::load(&path).unwrap().island, config.island);
    }

    #[test]
    fn saves_and_replaces_island_timing() {
        let dir = TestConfigDir::new("timing");
        let path = dir.0.join("config.toml");
        let mut config = AppConfig::default();
        config.save(&path).unwrap();
        config.island.expand_duration_ms = 380;
        config.island.hover_dwell_ms = 640;
        config.island.leave_grace_ms = 1250;
        config.island.salary_reactions = false;
        config.island.companion_device_limit = 2;
        config.island.compare_quota_windows = false;
        config.island.companion_shelf = false;
        config.island.island_icon_nav = false;
        config.island.quick_music_controls = false;
        config.island.switch_to_music_when_expanded = true;
        config.island.toast_duration_ms = 8800;
        config.save(&path).unwrap();
        let loaded = AppConfig::load(&path);
        assert_eq!(loaded.unwrap(), config);
    }

    #[test]
    fn default_dock_uses_modular_pills_shortcuts_and_hint() {
        let dock = Dock::default();
        assert_eq!(dock.bars[0].hide_mode, DockHideMode::AutoHide);
        assert!(dock.bars[0].edge_hint);
        assert_eq!(dock.bars[0].edge_align, 0.5);
        assert!(!dock.bars[0].show_labels);
        let [container] = dock.bars[0].containers.as_slice() else {
            panic!("the default Dock must contain only apps");
        };
        assert_eq!(container.id, "apps");
        assert_eq!(container.material, DockMaterial::ModularPills);
        assert_eq!(
            (
                container.opacity,
                container.glass,
                container.corner_radius,
                container.border
            ),
            (0.0, 0.7, 22.0, 1.0)
        );
        assert!(!container.reflection);
        assert_eq!(container.items.len(), 3);
        assert!(matches!(
            &container.items[1],
            DockItemConfig::App { target, label }
                if target == "shell:MyComputerFolder" && label == "我的电脑"
        ));
        assert!(matches!(
            &container.items[2],
            DockItemConfig::App { target, label }
                if target == "shell:RecycleBinFolder" && label == "回收站"
        ));

        let legacy: DockContainerConfig = toml::from_str("glass = 0.2").unwrap();
        assert_eq!(legacy.material, DockMaterial::ModularPills);
        let shelf: DockContainerConfig = toml::from_str("material = 'floating_shelf'").unwrap();
        assert_eq!(shelf.material, DockMaterial::FrostedIsland);
        let glass: DockContainerConfig = toml::from_str("material = 'apple_glass'").unwrap();
        assert_eq!(glass.material, DockMaterial::AppleGlass);
        assert_eq!(
            toml::from_str::<DockContainerConfig>(&toml::to_string(&glass).unwrap()).unwrap(),
            glass
        );
    }

    #[test]
    fn dock_monitor_device_id_is_optional_and_round_trips() {
        let mut legacy = AppConfig::parse("[[dock.bars]]\nid = 'left'\nmonitor = 'DISPLAY2'")
            .unwrap().dock.bars.remove(0);
        assert_eq!(legacy.monitor, "DISPLAY2");
        assert_eq!(legacy.monitor_device_id, None);
        assert!(!legacy.edge_hint);
        assert_eq!(toml::from_str::<DockBarConfig>("id = 'main'").unwrap().monitor, "primary");
        assert!(!legacy.reserve_work_area);
        assert!(legacy.click_through_gaps);
        assert!(legacy.show_hover_name);
        assert!(!toml::to_string(&legacy).unwrap().contains("monitor_device_id"));

        legacy.monitor_device_id = Some(r"\\?\DISPLAY#ACM1234#instance".into());
        legacy.edge_hint = true;
        legacy.edge_hint_style = DockEdgeHintStyle::Crescent;
        legacy.edge_hint_color = DockEdgeHintColor::Cyan;
        legacy.edge_hint_length = 96.0;
        legacy.edge_hint_thickness = 3.5;
        legacy.edge_hint_offset = 4.0;
        legacy.edge_hint_idle_opacity = 0.40;
        let mut config = AppConfig::default();
        config.dock.bars = vec![legacy.clone()];
        let dir = TestConfigDir::new("dock-monitor-device-id");
        let path = dir.0.join("config.toml");
        config.save(&path).unwrap();
        assert_eq!(AppConfig::load(&path).unwrap().dock.bars, vec![legacy]);
    }

    #[test]
    fn dock_config_preserves_defaults_and_rejects_invalid_bars() {
        let defaults = AppConfig::default();
        assert_eq!(
            AppConfig::parse("[general]\nautostart = false")
                .unwrap()
                .dock,
            defaults.dock
        );
        assert!(!defaults.dock.bars.is_empty());
        assert_eq!(defaults.dock.bars[0].edge, DockEdge::Floating);
        assert_eq!(defaults.dock.bars[0].position, None);
        assert_eq!(defaults.dock.bars[0].auto_hide_speed, DockAutoHideSpeed::VeryFast);
        for (stored, speed) in [
            ("normal", DockAutoHideSpeed::Normal),
            ("very_fast", DockAutoHideSpeed::VeryFast),
            ("ultra_fast", DockAutoHideSpeed::UltraFast),
        ] {
            let bar: DockBarConfig = toml::from_str(&format!("auto_hide_speed = '{stored}'")).unwrap();
            assert_eq!(bar.auto_hide_speed, speed);
            assert_eq!(toml::from_str::<DockBarConfig>(&toml::to_string(&bar).unwrap()).unwrap().auto_hide_speed, speed);
        }

        let disabled = AppConfig::parse("[dock]\nenabled = false\nbars = []").unwrap();
        assert!(!disabled.dock.enabled);
        assert!(disabled.dock.bars.is_empty());
        let implicit = AppConfig::parse("[dock]\nenabled = false").unwrap();
        assert_eq!(implicit.dock.bars, defaults.dock.bars);

        let text = r#"
[dock]
[[dock.bars]]
id = "left"
monitor = "DISPLAY2"
edge = "left"
edge_align = 0.2
hide_mode = "always_hide"
show_labels = true
[[dock.bars.containers]]
opacity = 0.7
tint_rgb = [40, 60, 80]
[[dock.bars.containers.items]]
type = "widget"
kind = "mini_spectrum"
"#;
        let parsed = AppConfig::parse(text).unwrap();
        let bar = &parsed.dock.bars[0];
        assert_eq!(bar.hide_mode, DockHideMode::AlwaysHide);
        assert_eq!(bar.edge_align, 0.2);
        assert!(bar.show_labels);
        assert_eq!(bar.icon_size, DockBarConfig::default().icon_size);
        assert_eq!(
            bar.containers[0].spacing,
            DockContainerConfig::default().spacing
        );
        assert!(matches!(
            bar.containers[0].items[0],
            DockItemConfig::Widget {
                kind: DockWidgetKind::MiniSpectrum,
                path: None
            }
        ));
        assert_eq!(
            AppConfig::parse(&toml::to_string_pretty(&parsed).unwrap()).unwrap(),
            parsed
        );
        let legacy_appbar = text.replace("hide_mode = \"always_hide\"", "hide_mode = \"appbar\"");
        assert_eq!(
            AppConfig::parse(&legacy_appbar).unwrap().dock.bars[0].hide_mode,
            DockHideMode::AlwaysVisible
        );
        let floating = text
            .replace("edge = \"left\"", "edge = \"floating\"")
            .replace("hide_mode = \"always_hide\"", "hide_mode = \"auto_hide\"");
        let floating = AppConfig::parse(&floating).unwrap();
        assert_eq!(floating.dock.bars[0].edge, DockEdge::Floating);
        assert_eq!(floating.dock.bars[0].hide_mode, DockHideMode::AutoHide);
        for invalid in [
            text.replace("edge_align = 0.2", "edge_align = 1.5"),
            text.replace("opacity = 0.7", "opacity = 3.0"),
            text.replace("opacity = 0.7", "slot_count = 0"),
            text.replace("opacity = 0.7", "slot_count = 25"),
            text.replace("kind = \"mini_spectrum\"", "kind = \"unsupported\""),
            "[[dock.bars]]\nid = \"duplicate\"\n[[dock.bars]]\nid = \"duplicate\"".into(),
        ] {
            assert!(AppConfig::parse(&invalid).is_err());
        }
    }

    #[test]
    fn dock_desktop_sync_config_backward_compatible_and_validated() {
        let legacy = AppConfig::parse("[dock]\n[[dock.bars]]\nid = 'main'").unwrap();
        assert_eq!(legacy.dock.bars[0].desktop_sync, None);

        let text = r#"
[dock]
[[dock.bars]]
id = "desktop-sync"
edge = "right"
hide_mode = "auto_hide"
[dock.bars.desktop_sync]
enabled = true
mode = "mirror"
include_public_desktop = false
max_items = 20
"#;
        let parsed = AppConfig::parse(text).unwrap();
        let sync = parsed.dock.bars[0].desktop_sync.as_ref().unwrap();
        assert!(sync.enabled);
        assert_eq!(sync.mode, DockDesktopSyncMode::Mirror);
        assert!(!sync.include_public_desktop);
        assert_eq!(sync.max_items, 20);
        assert_eq!(
            AppConfig::parse(&toml::to_string_pretty(&parsed).unwrap()).unwrap(),
            parsed
        );

        for invalid in [
            text.replace("max_items = 20", "max_items = 0"),
            text.replace("max_items = 20", "max_items = 25"),
            text.replace("mode = \"mirror\"", "mode = \"unknown\""),
        ] {
            assert!(AppConfig::parse(&invalid).is_err());
        }
    }

    #[test]
    fn add_desktop_sync_dock_bar_creates_right_autohide_bar() {
        let dir = std::env::temp_dir().join(format!(
            "lumi-core-desktop-sync-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let config_path = dir.join("config.toml");

        let mut config = AppConfig::default();
        let id1 = config.add_desktop_sync_dock_bar(&config_path).unwrap();
        assert_eq!(id1, "desktop-sync");
        let bar = config.dock.bars.iter().find(|b| b.id == id1).unwrap();
        assert_eq!(bar.edge, DockEdge::Right);
        assert_eq!(bar.hide_mode, DockHideMode::AutoHide);
        assert!(bar.edge_hint);
        let sync = bar.desktop_sync.as_ref().unwrap();
        assert!(sync.enabled);
        assert_eq!(sync.mode, DockDesktopSyncMode::Inbox);
        assert!(sync.include_public_desktop);
        assert_eq!(sync.max_items, 16);

        let id2 = config.add_desktop_sync_dock_bar(&config_path).unwrap();
        assert_eq!(id2, "desktop-sync-2");

        let state_path = AppConfig::desktop_sync_state_path(&config_path, &id1);
        assert!(state_path.ends_with(Path::new("cache").join("dock_desktop_sync").join("desktop-sync.json")));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unified_material_and_dock_follow_backward_compatible() {
        // 旧配置缺省 unified_material 时自动补齐 liquid_glass，原有显式 Dock 材质不被静默改写
        let legacy = AppConfig::parse(
            r#"
[aesthetics]
glass_refraction = true
"#,
        )
        .unwrap();
        assert_eq!(legacy.aesthetics.unified_material, "liquid_glass");
        assert_eq!(
            legacy.dock.bars[0].containers[0].material,
            DockMaterial::ModularPills
        );

        // 新变体 Follow / Acrylic / Obsidian 正常解析与映射
        assert_eq!(
            DockMaterial::Follow.resolve_surface_key("obsidian"),
            Some("obsidian")
        );
        assert_eq!(
            DockMaterial::Follow.resolve_surface_key("glass"),
            Some("liquid_glass")
        );
        assert_eq!(DockMaterial::Acrylic.resolve_surface_key("metal"), Some("acrylic"));
        assert_eq!(DockMaterial::Obsidian.resolve_surface_key("paper"), Some("obsidian"));
        assert_eq!(DockMaterial::Transparent.resolve_surface_key("paper"), None);
    }

    #[test]
    fn rejects_invalid_values_and_plaintext_fields() {
        assert!(AppConfig::parse("[visualizer]\nbar_count = 256").is_ok());
        assert!(AppConfig::parse("[visualizer]\nbar_count = 257").is_err());
        assert!(AppConfig::parse("[island]\nedge = 'center'").is_err());
        assert!(AppConfig::parse("[mail]\npassword = 'example'").is_err());
    }

    #[test]
    fn island_compact_typography_and_robot_padding_defaults_and_bounds() {
        let default_cfg = AppConfig::default();
        assert_eq!(default_cfg.island.compact_font_size, 12);
        assert_eq!(default_cfg.island.font_family, "auto");
        assert_eq!(default_cfg.island.robot_padding_left, 14);
        assert_eq!(default_cfg.island.robot_padding_right, 14);

        let parsed = AppConfig::parse(
            "[island]\ncompact_font_size = 14\nfont_family = 'yahei'\nrobot_padding_left = 20\nrobot_padding_right = 8",
        )
        .unwrap();
        assert_eq!(parsed.island.compact_font_size, 14);
        assert_eq!(parsed.island.font_family, "yahei");
        assert_eq!(parsed.island.robot_padding_left, 20);
        assert_eq!(parsed.island.robot_padding_right, 8);

        for invalid in [
            "[island]\ncompact_font_size = 9",
            "[island]\ncompact_font_size = 16",
            "[island]\nfont_family = 'comic_sans'",
            "[island]\nrobot_padding_left = 3",
            "[island]\nrobot_padding_right = 37",
        ] {
            assert!(AppConfig::parse(invalid).is_err(), "expected invalid: {invalid}");
        }
    }

    #[test]
    fn desktop_lyrics_defaults_validation_and_layout_reset() {
        let parsed = AppConfig::parse("").unwrap();
        assert!(!parsed.lyrics.enabled);
        assert_eq!(parsed.lyrics.layer, "floating");
        assert_eq!(parsed.lyrics.style, "fluid");
        assert_eq!(parsed.lyrics.render_mode, "yrc");
        assert!(parsed.lyrics.show_translation);
        assert_eq!(parsed.lyrics.font_size, 23);
        assert_eq!(parsed.lyrics.anchor, "center");
        assert_eq!(parsed.lyrics.width_mode, "standard");
        assert!(!parsed.lyrics.can_edit_layout());
        assert!(!parsed.lyrics.mirror && parsed.lyrics.display.is_empty());
        let mut saved = AppConfig::parse("[lyrics]\ndisplay = 'panel-2'\nmirror = true")
            .unwrap()
            .lyrics;
        let roundtrip: DesktopLyrics = toml::from_str(&toml::to_string(&saved).unwrap()).unwrap();
        assert_eq!(saved, roundtrip);
        saved.reset_default_layout();
        assert!(saved.display.is_empty() && saved.mirror);

        let mut custom = parsed.lyrics.clone();
        custom.style = "dual".into();
        custom.font_size = 30;
        custom.show_translation = false;
        custom.position = Some([120.0, 240.0]);
        custom.size = Some([640.0, 140.0]);
        custom.anchor = "floating".into();
        custom.width_mode = "half".into();
        custom.reset_default_layout();
        assert_eq!(custom.position, None);
        assert_eq!(custom.size, None);
        assert_eq!(custom.anchor, "center");
        assert_eq!(custom.width_mode, "standard");
        assert_eq!(custom.style, "dual");
        assert_eq!(custom.font_size, 30);
        assert!(!custom.show_translation);

        for invalid in [
            "[lyrics]\nlayer = 'overlay'",
            "[lyrics]\nstyle = 'unknown'",
            "[lyrics]\nrender_mode = 'krc'",
            "[lyrics]\nalign = 'justify'",
            "[lyrics]\nanchor = 'top_left'",
            "[lyrics]\nwidth_mode = 'wide'",
            "[lyrics]\ntheme_mode = 'sepia'",
            "[lyrics]\nfont_size = 15",
            "[lyrics]\nfont_size = 39",
            "[lyrics]\nopacity = 0.2",
            "[lyrics]\nopacity = 1.2",
            "[lyrics]\nopacity = nan",
            "[lyrics]\noffset_ms = -10001",
            "[lyrics]\noffset_ms = 10001",
            "[lyrics]\nposition = [nan, 10.0]",
            "[lyrics]\nsize = [100.0, 100.0]",
            "[lyrics]\nsize = [600.0, 50.0]",
        ] {
            assert!(AppConfig::parse(invalid).is_err(), "expected invalid: {invalid}");
        }
    }

    #[test]
    fn resolves_config_directory_inside_project_root() {
        let dir = AppConfig::data_dir();
        assert_eq!(dir.file_name().and_then(|n| n.to_str()), Some("config"));
        assert!(dir.parent().is_some_and(|p| p.join("Cargo.toml").is_file()));
        assert_eq!(AppConfig::path().unwrap(), dir.join("config.toml"));
    }
}
