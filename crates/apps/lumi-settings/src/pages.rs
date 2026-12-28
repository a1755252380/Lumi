use std::sync::LazyLock;

use lumi_core::config::{
    AppConfig, Dock, DockAutoHideSpeed, DockBarConfig, DockContainerConfig,
    DockDesktopSyncConfig, DockDesktopSyncMode, DockEdge, DockEdgeHintColor, DockEdgeHintStyle,
    DockHideMode, DockMaterial, Island, IslandExpandedSize, IslandPanelSlot, MAX_SPECTRUM_BARS,
};

/// An unfiltered audio endpoint supplied by the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioDeviceEntry {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

impl AudioDeviceEntry {
    fn matches(&self, entry: &str) -> bool {
        let entry = entry.to_lowercase();
        entry == self.id.to_lowercase() || entry == self.name.to_lowercase()
    }

    pub(super) fn is_hidden(&self, config: &AppConfig) -> bool {
        config
            .audio
            .hidden_devices
            .iter()
            .any(|entry| self.matches(entry))
    }

    pub(super) fn set_hidden(&self, config: &mut AppConfig, hidden: bool) {
        let entries = &mut config.audio.hidden_devices;
        entries.retain(|entry| !self.matches(entry));
        if hidden {
            entries.push(self.name.clone());
        }
    }
}

pub(super) const ISLAND_LOOK_TAB: usize = 1;
pub(super) const DOCK_TAB: usize = 4;
pub(super) const AUDIO_TAB: usize = 5;
pub(super) const DEVICES_TAB: usize = 6;
pub(super) const DEVICES_ENABLED_ROW: usize = 1;
#[cfg(test)]
const COMPANION_TAB: usize = 7;
static DEFAULT_DOCK: LazyLock<Dock> = LazyLock::new(Dock::default);
static DEFAULT_DESKTOP_SYNC: LazyLock<DockDesktopSyncConfig> =
    LazyLock::new(DockDesktopSyncConfig::default);

fn desktop_sync(config: &AppConfig, dock: usize) -> &DockDesktopSyncConfig {
    bar(config, dock)
        .desktop_sync
        .as_ref()
        .unwrap_or(&DEFAULT_DESKTOP_SYNC)
}

fn desktop_sync_mut(config: &mut AppConfig, dock: usize) -> &mut DockDesktopSyncConfig {
    bar_mut(config, dock)
        .desktop_sync
        .get_or_insert_with(DockDesktopSyncConfig::default)
}

fn bar(config: &AppConfig, dock: usize) -> &DockBarConfig {
    config
        .dock
        .bars
        .get(dock)
        .unwrap_or_else(|| &DEFAULT_DOCK.bars[0])
}

fn bar_mut(config: &mut AppConfig, dock: usize) -> &mut DockBarConfig {
    if config.dock.bars.is_empty() {
        config.dock.bars.push(DEFAULT_DOCK.bars[0].clone());
    }
    &mut config.dock.bars[dock]
}

fn container(config: &AppConfig, dock: usize) -> &DockContainerConfig {
    bar(config, dock)
        .containers
        .first()
        .unwrap_or_else(|| &DEFAULT_DOCK.bars[0].containers[0])
}

fn container_mut(config: &mut AppConfig, dock: usize) -> &mut DockContainerConfig {
    let bar = bar_mut(config, dock);
    if bar.containers.is_empty() {
        bar.containers
            .push(DEFAULT_DOCK.bars[0].containers[0].clone());
    }
    &mut bar.containers[0]
}

fn set_dock_edge(config: &mut AppConfig, dock: usize, edge: DockEdge) {
    let bar = bar_mut(config, dock);
    if edge == DockEdge::Floating && bar.edge != DockEdge::Floating {
        bar.position = None;
    }
    bar.edge = edge;
}

fn set_dock_material(config: &mut AppConfig, dock: usize, material: DockMaterial) {
    let style = container_mut(config, dock);
    style.material = material;
    // 换材质只调整外观，保留多行、固定网格和各容器独立的布局，并清理旧材质遗留的覆盖色；
    // 五套新材质均不启用会在 Win11 24H2/25H2 圆角外溢出直角框的 BlurBehind 副窗。
    style.opacity = 0.0;
    style.tint_rgb = None;
    style.border_rgb = None;
    style.real_backdrop_blur = false;
    if matches!(
        material.surface(),
        DockMaterial::Transparent | DockMaterial::Borderless
    ) {
        style.glass = 0.0;
        style.border = 0.0;
    } else {
        style.glass = 0.7;
        style.corner_radius = 22.0;
        style.border = 1.0;
    }
}

fn set_dock_hide_mode(config: &mut AppConfig, dock: usize, mode: DockHideMode) {
    bar_mut(config, dock).hide_mode = mode;
}

fn set_dock_edge_hint_style(config: &mut AppConfig, dock: usize, style: DockEdgeHintStyle) {
    let bar = bar_mut(config, dock);
    bar.edge_hint_style = style;
    let preset = style.preset();
    bar.edge_hint_length = preset.length;
    bar.edge_hint_thickness = preset.thickness;
    bar.edge_hint_offset = preset.offset;
    bar.edge_hint_idle_opacity = preset.idle_opacity;
}

pub(super) struct Binding<T> {
    read: fn(&AppConfig, usize) -> &T,
    write: fn(&mut AppConfig, usize) -> &mut T,
}

impl<T> Binding<T> {
    pub fn read<'a>(&self, config: &'a AppConfig, dock: usize) -> &'a T {
        (self.read)(config, dock)
    }

    pub fn write(&self, config: &mut AppConfig, dock: usize, value: T) {
        *(self.write)(config, dock) = value;
    }

    fn reset(&self, config: &mut AppConfig, dock: usize, defaults: &AppConfig)
    where
        T: Clone,
    {
        self.write(config, dock, self.read(defaults, 0).clone());
    }
}

pub(super) struct Slider {
    binding: SliderBinding,
    pub min: u32,
    pub max: u32,
    pub step: u32,
    pub unit: &'static str,
}

enum SliderBinding {
    Integer(Binding<u32>),
    IslandDimension(usize),
    Decimal(Binding<f32>, f32),
    DockColumns,
    DockRows,
}

impl Slider {
    pub fn read(&self, config: &AppConfig, dock: usize) -> u32 {
        match &self.binding {
            SliderBinding::Integer(binding) => *binding.read(config, dock),
            SliderBinding::IslandDimension(axis) => config.island.expanded_dimensions()[*axis],
            SliderBinding::Decimal(binding, scale) => {
                (binding.read(config, dock) * scale).round() as u32
            }
            SliderBinding::DockColumns => {
                let c = container(config, dock);
                c.columns.or(c.slot_count).unwrap_or(0)
            }
            SliderBinding::DockRows => container(config, dock).rows.max(1),
        }
    }

    pub fn write(&self, config: &mut AppConfig, dock: usize, value: u32) {
        let value = value.clamp(self.min, self.max);
        match &self.binding {
            SliderBinding::Integer(binding) => binding.write(config, dock, value),
            SliderBinding::IslandDimension(axis) => {
                let mut dimensions = config.island.expanded_dimensions();
                dimensions[*axis] = value;
                config.island.custom_expanded_size = dimensions;
                config.island.expanded_size = IslandExpandedSize::Custom;
            }
            SliderBinding::Decimal(binding, scale) => {
                binding.write(config, dock, value as f32 / scale)
            }
            SliderBinding::DockColumns => {
                let c = container_mut(config, dock);
                let cols = (value != 0).then_some(value);
                c.columns = cols;
                c.slot_count = cols;
            }
            SliderBinding::DockRows => {
                container_mut(config, dock).rows = value.max(1);
            }
        }
    }

    fn reset(&self, config: &mut AppConfig, dock: usize, defaults: &AppConfig) {
        match &self.binding {
            SliderBinding::Integer(binding) => binding.reset(config, dock, defaults),
            SliderBinding::IslandDimension(axis) => {
                config.island.custom_expanded_size[*axis] = defaults.island.custom_expanded_size[*axis];
            }
            SliderBinding::Decimal(binding, _) => binding.reset(config, dock, defaults),
            SliderBinding::DockColumns => {
                let c = container_mut(config, dock);
                c.columns = None;
                c.slot_count = None;
            }
            SliderBinding::DockRows => container_mut(config, dock).rows = 1,
        }
    }

}

pub(super) enum Control {
    Toggle(Binding<bool>),
    Slider(Slider),
    Choices(Choices),
    StandbyIcon(usize),
    Hotkey(Binding<String>),
    TaskbarText(Binding<String>),
    OpenDiagnostics,
    OpenDeviceAudit,
    OpenDataDirectory,
    StorageDirectory(lumi_core::storage_paths::StorageKind),
    ExpressionPreviews(&'static str),
    Section,
    ResetAll,
    Info,
}

pub(super) struct Choices {
    pub labels: &'static [&'static str],
    pub selected: fn(&AppConfig, usize) -> Option<usize>,
    pub write: fn(&mut AppConfig, usize, usize),
    pub enabled: fn(&AppConfig, usize, usize) -> bool,
}

pub(super) struct Row {
    pub title: &'static str,
    pub description: &'static str,
    pub control: Control,
    pub presets: bool,
}

macro_rules! binding {
    ($($field:ident).+) => {
        Binding {
            read: |config, _| &config.$($field).+,
            write: |config, _| &mut config.$($field).+,
        }
    };
}

macro_rules! toggle {
    ($title:literal, $desc:literal, $($field:ident).+) => {
        Row {
            title: $title,
            description: $desc,
            control: Control::Toggle(binding!($($field).+)),
            presets: false,
        }
    };
}

macro_rules! slider {
    ($title:literal, $desc:literal, $($field:ident).+, $min:literal, $max:expr, $step:literal, $unit:literal, $presets:literal) => {
        Row {
            title: $title,
            description: $desc,
            control: Control::Slider(Slider {
                binding: SliderBinding::Integer(binding!($($field).+)),
                min: $min,
                max: $max,
                step: $step,
                unit: $unit,
            }),
            presets: $presets,
        }
    };
}

macro_rules! choice_row {
    ($title:literal, $desc:literal, |$config:ident, $dock:tt| $read:expr, $write:expr, $enabled:expr, [$(($label:literal, $value:expr)),+ $(,)?]) => {
        Row {
            title: $title,
            description: $desc,
            control: Control::Choices(Choices {
                labels: &[$($label),+],
                selected: |$config, $dock| {
                    let current = $read;
                    [$($value),+].iter().position(|value| current == *value)
                },
                write: |config, dock, choice| {
                    ($write)(config, dock, [$($value),+][choice].into());
                },
                enabled: $enabled,
            }),
            presets: false,
        }
    };
}

macro_rules! choices {
    ($title:literal, $desc:literal, taskbar.$field:ident, TASKBAR_MODES) => {
        choices!($title, $desc, taskbar.$field, &[
            ("全透明", "clear"), ("毛玻璃", "blur"), ("亚克力", "acrylic"), ("系统默认", "normal"),
            ("云母", "mica"), ("纯色", "solid"), ("渐变", "gradient")
        ])
    };
    ($title:literal, $desc:literal, taskbar.$field:ident, TASKBAR_MODES_OR_INHERIT) => {
        choices!($title, $desc, taskbar.$field, &[
            ("继承默认", "inherit"), ("全透明", "clear"), ("毛玻璃", "blur"), ("亚克力", "acrylic"),
            ("系统默认", "normal"), ("云母", "mica"), ("纯色", "solid"), ("渐变", "gradient")
        ])
    };
    ($title:literal, $desc:literal, $($field:ident).+, &[$(($label:literal, $value:expr)),+ $(,)?]) => {
        choice_row!(
            $title, $desc,
            |config, _| config.$($field).+.as_str(),
            |config: &mut AppConfig, _, value| config.$($field).+ = value,
            |_, _, _| true,
            [$(($label, $value)),+]
        )
    };
}

macro_rules! percent_slider {
    ($title:literal, $desc:literal, $field:ident, $min:literal, $max:literal, $step:literal, $scale:literal, $unit:literal) => {
        Row {
            title: $title,
            description: $desc,
            control: Control::Slider(Slider {
                binding: SliderBinding::Decimal(binding!(visualizer.$field), $scale),
                min: $min, max: $max, step: $step, unit: $unit,
            }),
            presets: false,
        }
    };
}

const fn section(title: &'static str) -> Row {
    Row { title, description: "", control: Control::Section, presets: false }
}

const fn island_dimension(title: &'static str, axis: usize) -> Row {
    Row {
        title,
        description: "",
        control: Control::Slider(Slider {
            binding: SliderBinding::IslandDimension(axis),
            min: Island::STANDARD_EXPANDED_SIZE[axis],
            max: Island::MAX_EXPANDED_SIZE[axis],
            step: 1,
            unit: "px",
        }),
        presets: false,
    }
}

macro_rules! dock_slider {
    ($title:literal, $desc:literal, $read:ident, $mut:ident, $field:ident, $min:literal, $max:literal, $step:literal, $unit:literal, $scale:literal) => {
        Row {
            title: $title,
            description: $desc,
            control: Control::Slider(Slider {
                binding: SliderBinding::Decimal(
                    Binding {
                        read: |config, dock| &$read(config, dock).$field,
                        write: |config, dock| &mut $mut(config, dock).$field,
                    },
                    $scale,
                ),
                min: $min,
                max: $max,
                step: $step,
                unit: $unit,
            }),
            presets: false,
        }
    };
}

const fn expression_previews(group: &'static str) -> Row {
    Row { title: group, description: "", control: Control::ExpressionPreviews(group), presets: false }
}

pub(super) struct Tab {
    pub nav: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub rows: &'static [Row],
}

impl Tab {
    pub fn reset(&self, config: &mut AppConfig, dock: usize) {
        let defaults = AppConfig::default();
        self.reset_rows(config, dock, &defaults, 0..self.rows.len());
    }

    fn reset_rows(&self, config: &mut AppConfig, dock: usize, defaults: &AppConfig, range: std::ops::Range<usize>) {
        for row in &self.rows[range] {
            match &row.control {
                Control::Toggle(binding) => binding.reset(config, dock, defaults),
                Control::Slider(slider) => slider.reset(config, dock, defaults),
                Control::Choices(choices) => {
                    if let Some(index) = (choices.selected)(defaults, 0) {
                        (choices.write)(config, dock, index);
                    }
                }
                Control::StandbyIcon(slot) => {
                    config.island.standby_icons[*slot] = defaults.island.standby_icons[*slot].clone();
                }
                Control::Hotkey(binding) | Control::TaskbarText(binding) => binding.reset(config, dock, defaults),
                Control::OpenDiagnostics
                | Control::OpenDeviceAudit
                | Control::OpenDataDirectory
                | Control::StorageDirectory(_)
                | Control::ResetAll
                | Control::ExpressionPreviews(_)
                | Control::Section
                | Control::Info => {}
            }
        }
    }
}

/// 页面编号会被多个标签共用。按展示分组定位，分组缺失时禁止回退为整页清空。
pub(super) fn reset_section(tab: usize, section: usize, config: &mut AppConfig) {
    let Some(range) = section_range(tab, section) else { return };
    let page = &TABS[tab];
    let defaults = AppConfig::default();
    page.reset_rows(config, 0, &defaults, range);
    if tab == ISLAND_LOOK_TAB && section == 1 {
        config.island.expanded_slots = IslandPanelSlot::DEFAULT_ORDER.to_vec();
    }
    if tab == AESTHETICS_TAB && section == 1 {
        let d = lumi_core::config::DesktopAesthetics::default();
        config.aesthetics.ambient_color_sync = d.ambient_color_sync;
        config.aesthetics.auto_day_night_theme = d.auto_day_night_theme;
        config.aesthetics.hide_desktop_icons = d.hide_desktop_icons;
        config.aesthetics.ambient_particles = d.ambient_particles;
        return;
    }
    if tab == PROGRAM_TAB && section == 0 {
        config.general.settings_theme = defaults.general.settings_theme;
        config.general.settings_accent = defaults.general.settings_accent;
    }
}

pub(super) fn section_range(tab: usize, section: usize) -> Option<std::ops::Range<usize>> {
    let rows = TABS.get(tab)?.rows;
    let marker = |n| rows.iter().enumerate()
        .filter_map(|(i, row)| matches!(row.control, Control::Section).then_some(i)).nth(n);
    match (tab, section) {
        (ISLAND_LOOK_TAB, 0) => Some(0..marker(0)?),
        (ISLAND_LOOK_TAB, 1) => Some(marker(1)?.checked_sub(3)?..marker(1)?),
        (ISLAND_LOOK_TAB, 2) => Some(marker(0)? + 1..marker(0)? + 6),
        (ISLAND_LOOK_TAB, 4) => Some(marker(1)? + 1..rows.len()),
        (PROGRAM_TAB, 0) => Some(0..0),
        (PROGRAM_TAB, 1) => Some(0..marker(1)?),
        (PROGRAM_TAB, 2) => Some(marker(1)?..marker(2)?),
        _ => None,
    }
}

pub(super) fn reset_tab(tab: usize, config: &mut AppConfig, dock: usize) {
    TABS[tab].reset(config, dock);
    if tab == 0 {
        config.aesthetics.osd_takeover_volume_brightness =
            lumi_core::config::DesktopAesthetics::default().osd_takeover_volume_brightness;
    }
    if tab == ISLAND_LOOK_TAB {
        config.island.expanded_slots = IslandPanelSlot::DEFAULT_ORDER.to_vec();
        // 渠道和密钥由服务中心独立管理。上方字段重置已关闭自动联网。
        config.island.bubble_ai.skill_md_path.clear();
        config.island.companion_preferences = Default::default();
    }
    if tab == AUDIO_TAB {
        config.audio.hidden_devices = AppConfig::default().audio.hidden_devices;
    }
}

/// 按任务栏子分区独立恢复默认设置（0=外观 1=智能隐藏与信息组件 2=鼠标手势）。
pub(super) fn reset_taskbar_section(section: usize, config: &mut AppConfig) {
    let d = lumi_core::config::Taskbar::default();
    let t = &mut config.taskbar;
    match section {
        0 => {
            t.enabled = d.enabled;
            t.use_win11_tap = d.use_win11_tap;
            t.desktop_mode = d.desktop_mode;
            t.maximized_mode = d.maximized_mode;
            t.smart_scenes = d.smart_scenes;
            t.window_mode = d.window_mode;
            t.search_mode = d.search_mode;
            t.fullscreen_mode = d.fullscreen_mode;
            t.rules = d.rules;
            t.custom_tint = d.custom_tint;
            t.tint_hex = d.tint_hex;
            t.tint_opacity = d.tint_opacity;
            t.wallpaper_tint = d.wallpaper_tint;
            t.gradient_end_hex = d.gradient_end_hex;
            t.separate_theme_modes = d.separate_theme_modes;
            t.light_desktop_mode = d.light_desktop_mode;
            t.light_maximized_mode = d.light_maximized_mode;
            t.hover_mode = d.hover_mode;
            t.battery_saver_downgrade = d.battery_saver_downgrade;
            t.rdp_downgrade = d.rdp_downgrade;
        }
        1 => {
            t.hide_mode = d.hide_mode;
            t.hide_apps = d.hide_apps;
            t.release_workarea = d.release_workarea;
            t.show_delay = d.show_delay;
            t.hide_delay = d.hide_delay;
            t.wake_edge = d.wake_edge;
            t.hide_widgets = d.hide_widgets;
            t.hide_search = d.hide_search;
            t.hide_task_view = d.hide_task_view;
            t.info_widget_enabled = d.info_widget_enabled;
            t.info_widget_mode = d.info_widget_mode;
            t.info_widget_side = d.info_widget_side;
            t.info_widget_refresh_ms = d.info_widget_refresh_ms;
        }
        2 => {
            t.middle_open = d.middle_open;
            t.middle_action = d.middle_action;
            t.double_desktop = d.double_desktop;
            t.double_action = d.double_action;
            t.clock_double_click = d.clock_double_click;
            t.wheel_volume = d.wheel_volume;
            t.wheel_desktop = d.wheel_desktop;
            t.wheel_brightness = d.wheel_brightness;
            t.corner_bl_action = d.corner_bl_action;
            t.corner_br_action = d.corner_br_action;
        }
        _ => {}
    }
}

pub(super) const MAIL_TAB: usize = 8;
pub(super) const QUOTA_TAB: usize = 9;
const PROGRAM_TAB: usize = 10;
pub(super) const EXTENSIONS_TAB: usize = 11;
pub(super) const PLUGIN_SETTINGS_TAB: usize = 12;
pub(super) const AESTHETICS_TAB: usize = 17;
pub(super) const CHAT_TAB: usize = 18;
pub(super) const LYRICS_TAB: usize = 19;

pub(super) const TABS: [Tab; 20] = [
    Tab {
        nav: "灵动岛交互",
        title: "灵动岛 · 交互与动效",
        description: "",
        rows: &[
            slider!(
                "展开与收起速度",
                "",
                island.expand_duration_ms,
                100,
                600,
                10,
                " ms",
                true
            ),
            slider!(
                "鼠标悬停等待",
                "",
                island.hover_dwell_ms,
                0,
                800,
                10,
                " ms",
                false
            ),
            slider!(
                "移开后收起延迟",
                "",
                island.leave_grace_ms,
                50,
                1000,
                10,
                " ms",
                false
            ),
            slider!(
                "轻量提示停留时间",
                "",
                island.toast_duration_ms,
                1000,
                6000,
                100,
                " ms",
                false
            ),
            choices!(
                "应用在前台时",
                "沉到桌面置于窗口后；隐藏后悬停原位置唤回",
                island.app_open_policy,
                &[
                    ("点击展开", "click_only"),
                    ("沉到桌面", "demote"),
                    ("隐藏", "hide")
                ]
            ),
            toggle!("自动避让", "非全屏时沿停靠边自动避开窗口", island.auto_avoidance),
            toggle!("启用挤压态", "仅「点击展开」生效：无避让空间时贴边挤压显示", island.squeeze_enabled),
            choices!("挤压表情", "", island.squeeze_style,
                &[("自动", "auto"), ("探头偷看", "peek"), ("压扁挣扎", "struggle"),
                    ("努力顶出", "push"), ("委屈被挤", "pout")]),
            slider!("挤压厚度", "", island.squeeze_thickness, 6, 14, 1, " DIP", false),
            choices!("出场动画", "", island.entrance_animation,
                &[("机器人拉出", "robot_pull"), ("探头滑出", "peek_slide"),
                    ("液态滴落", "liquid_drop"), ("弹性蹦出", "spring_pop"),
                    ("扫描开机", "cyber_scan"), ("光缝传送", "portal_warp"),
                    ("自动随机", "random"), ("关闭", "off")]),
            toggle!(
                "展开时自动切到音乐页",
                "",
                island.switch_to_music_when_expanded
            ),
            toggle!(
                "搭子工资联动",
                "",
                island.salary_reactions
            ),
            slider!("搭子设备数量", "", island.companion_device_limit, 1, 4, 1, " 台", false),
            toggle!("合并显示多模型额度", "同账户多周期额度合并在一页显示", island.compare_quota_windows),
            toggle!("搭子显示置物架", "无通知时显示暂存文件数", island.companion_shelf),
            toggle!("底部图标导航", "高度不足 280px 时自动回退顶部页签", island.island_icon_nav),
            toggle!("悬停快捷控歌", "", island.quick_music_controls),
        ],
    },
    Tab {
        nav: "灵动岛外观",
        title: "灵动岛 · 外观与显示",
        description: "",
        rows: &[
            toggle!("开启灵动岛", "", island.enabled),
            choice_row!(
                "待机显示", "",
                |config, _| config.island.show_idle,
                |config: &mut AppConfig, _, value| config.island.show_idle = value,
                |_, _, _| true,
                [("常驻显示", true), ("悬停呼出", false)]
            ),
            choices!(
                "灵动岛配色", "",
                island.theme_mode,
                &[("跟随壁纸", "auto"), ("深色", "dark"), ("浅色", "light")]
            ),
            choices!(
                "停靠位置",
                "",
                island.edge,
                &[
                    ("顶部", "top"),
                    ("底部", "bottom"),
                    ("左侧", "left"),
                    ("右侧", "right")
                ]
            ),
            choices!(
                "外观造型",
                "",
                island.style,
                &[("顶部刘海", "notch"), ("悬浮胶囊", "pill")]
            ),
            choice_row!(
                "展开尺寸",
                "",
                |config, _| config.island.expanded_size,
                |config: &mut AppConfig, _, value| config.island.expanded_size = value,
                |_, _, _| true,
                [
                    ("标准", IslandExpandedSize::Standard),
                    ("大", IslandExpandedSize::Large),
                    ("特大", IslandExpandedSize::ExtraLarge),
                    ("自定义", IslandExpandedSize::Custom),
                ]
            ),
            island_dimension("展开宽度", 0),
            island_dimension("展开高度", 1),
            toggle!(
                "显示实时歌词",
                "",
                island.show_lyrics
            ),
            toggle!(
                "显示系统状态提示",
                "",
                island.show_system_indicators
            ),
            toggle!("显示额度监控页", "", island.show_quota_tab),
            toggle!("显示无线外设", "", island.show_device_tab),
            choices!(
                "灵动岛字体",
                "",
                island.font_family,
                &[("默认（寒蝉半圆体）", "auto"), ("MiSans", "misans"), ("微软雅黑", "yahei"), ("Segoe UI", "segoe")]
            ),
            slider!(
                "缩略态字号",
                "",
                island.compact_font_size,
                10,
                15,
                1,
                " DIP",
                false
            ),
            slider!(
                "表情左间距",
                "",
                island.robot_padding_left,
                4,
                36,
                1,
                " DIP",
                false
            ),
            slider!(
                "表情右间距",
                "",
                island.robot_padding_right,
                4,
                36,
                1,
                " DIP",
                false
            ),
            choices!(
                "灵动岛材质皮肤",
                "切换经典硬件黑、液态透明玻璃或极简流光条外观",
                island.material_skin,
                &[
                    ("经典硬件黑", "default"),
                    ("液态玻璃", "liquid_glass"),
                    ("极简流光", "aurora_bar")
                ]
            ),
            choices!(
                "小生命表情皮肤",
                "切换经典三点、像素微光或极简线稿表情风格",
                island.face_skin,
                &[
                    ("经典三点", "dots"),
                    ("像素微光", "pixel"),
                    ("极简线稿", "minimal_line")
                ]
            ),
            section("表情"),
            toggle!("状态表情", "", island.robot_expressions),
            toggle!("桌面陪伴", "仅依据本机活动时间与光标位置，不读取输入内容", island.robot_companionship),
            choices!(
                "陪伴性格",
                "控制互动与彩蛋触发频率",
                island.robot_companion_style,
                &[("安静", "quiet"), ("克制陪伴", "balanced"), ("戏精搭子", "playful")]
            ),
            toggle!("表情动效", "", island.robot_face_motion),
            toggle!("手势联动", "", island.robot_gestures),
            expression_previews("日常"),
            expression_previews("陪伴"),
            expression_previews("音乐"),
            expression_previews("工作"),
            expression_previews("工资"),
            expression_previews("天气"),
            expression_previews("系统"),
            expression_previews("AI"),
            expression_previews("避让"),
            expression_previews("游戏"),
            expression_previews("彩蛋"),
            toggle!("自动显示外设电量", "对设为「自动外设」的槽位显示电量", island.show_standby_devices),
            Row { title: "左侧图标", description: "", control: Control::StandbyIcon(0), presets: false },
            Row { title: "右侧图标", description: "", control: Control::StandbyIcon(1), presets: false },
            section("气泡与语言"),
            toggle!("灵动岛气泡提示", "", island.robot_bubbles),
            choices!(
                "气泡风格方案",
                "智能双轨按场景自动匹配四种气泡形态",
                island.robot_bubble_style,
                &[
                    ("智能双轨", "auto"),
                    ("侧翼胶囊", "side_pill"),
                    ("无缝对话泡", "seamless"),
                    ("Linear 流光条", "linear_bar"),
                    ("空气感弹幕", "air_mist"),
                ]
            ),
            choices!(
                "气泡停靠方向",
                "",
                island.robot_bubble_position,
                &[("自动跟随", "auto"), ("侧翼齐平", "side")]
            ),
            toggle!(
                "AI 后台文案池（L2）",
                "定时缓存短句，离线或空池时回退本地文案",
                island.bubble_ai.l2_enabled
            ),
            toggle!(
                "稀有节点实时生成（L3）",
                "",
                island.bubble_ai.l3_enabled
            ),
            slider!(
                "L2 后台补货冷却",
                "",
                island.bubble_ai.refill_cooldown_hours,
                1,
                24,
                1,
                " 小时",
                false
            ),
            slider!(
                "L2 补货触发水位",
                "",
                island.bubble_ai.low_watermark,
                1,
                10,
                1,
                " 条",
                false
            ),
        ],
    },
    Tab {
        nav: "桌面频谱",
        title: "桌面音乐频谱",
        description: "",
        rows: &[
            toggle!(
                "开启桌面频谱",
                "",
                visualizer.enabled
            ),
            choice_row!("频谱音源", "应用可多选，「系统输出」独占",
                |config, _| config.visualizer.source.as_str(),
                |config: &mut AppConfig, _, name: String| config.visualizer.toggle_source(&name),
                |_, _, _| true, [
                ("系统输出", "system"), ("网易云音乐", "cloudmusic.exe"), ("QQ 音乐", "qqmusic.exe"),
                ("Spotify", "spotify.exe"), ("酷狗", "kugou.exe"), ("酷我", "kwmusic.exe"), ("波点音乐", "bodian_pc.exe"),
                ("Chrome", "chrome.exe"), ("Edge", "msedge.exe"), ("Firefox", "firefox.exe")
            ]),
            choices!("律动响应", "", visualizer.response, &[
                ("轻柔", "soft"), ("均衡", "balanced"), ("节奏", "beat")
            ]),
            toggle!("实时预览", "", visualizer.live_preview),
            choice_row!(
                "波形样式",
                "",
                |config, _| config.visualizer.spectrum_style(),
                |config: &mut AppConfig, _, value| config.visualizer.style = value,
                |_, _, _| true,
                [
                    ("极光纱幕", "aurora_curtain"),
                    ("液态时间线", "liquid_timeline"),
                    ("镜湖声影", "mirror_lake"),
                    ("微光地平线", "silk_horizon"),
                    ("声学等高线", "acoustic_contours"),
                    ("琉璃悬浮光柱", "frosted_pillars"),
                    ("苍穹极镜", "aurora_mirror"),
                    ("蝶翼声波", "symphony_wings"),
                    ("悬镜音弦", "mirrored_strings"),
                ]
            ),
            toggle!(
                "静音时呼吸",
                "",
                visualizer.idle_breathing
            ),
            slider!(
                "频谱柱数量",
                "",
                visualizer.bar_count,
                8,
                MAX_SPECTRUM_BARS,
                2,
                " 根",
                false
            ),
            percent_slider!("阻尼柔和度", "数值越小回落越慢", damping_decay, 5, 22, 1, 100.0, "decimal"),
            percent_slider!("视觉存在感", "", presence_scale, 45, 135, 5, 100.0, "%"),
            choice_row!(
                "物理阻尼与存在感",
                "仅重置阻尼与存在感",
                |config, _| config.visualizer.damping_decay != 0.11 || config.visualizer.presence_scale != 1.0,
                |config: &mut AppConfig, _, _: bool| {
                    let defaults = lumi_core::config::Visualizer::default();
                    config.visualizer.damping_decay = defaults.damping_decay;
                    config.visualizer.presence_scale = defaults.presence_scale;
                },
                |_, _, _| true,
                [("重置", false)]
            ),
            percent_slider!("响应灵敏度", "", sensitivity, 50, 250, 5, 100.0, "%"),
            percent_slider!("边缘羽化", "", edge_feather_ratio, 0, 40, 1, 100.0, "%"),
            percent_slider!("频谱不透明度", "", opacity, 20, 100, 1, 100.0, "%"),
            section("位置"),
            toggle!("全屏暂停", "", visualizer.pause_fullscreen),
            toggle!("电池省电", "电池供电时降帧并暂停静音呼吸", visualizer.battery_saver),
            choice_row!(
                "显示位置",
                "",
                |config, _| match config.visualizer.mount.as_str() {
                    "floating" => "desktop_workerw",
                    mount => mount,
                },
                |config: &mut AppConfig, _, value| config.visualizer.mount = value,
                |_, _, _| true,
                [("桌面背景层", "desktop_workerw"), ("仅在灵动岛内", "embedded_only")]
            ),
            choices!(
                "对齐位置",
                "",
                visualizer.anchor,
                &[("自由悬浮", "floating"), ("任务栏上方", "above_taskbar"), ("屏幕底部", "screen_bottom")]
            ),
            choice_row!(
                "铺展宽度",
                "",
                |config, _| config.visualizer.size_mode,
                |config: &mut AppConfig, _, mode| config.visualizer.size_mode = mode,
                |config, _, _| config.visualizer.mount != "embedded_only",
                [
                    ("标准", lumi_core::config::SpectrumSizeMode::Standard),
                    ("半宽", lumi_core::config::SpectrumSizeMode::HalfWidth),
                    ("全宽", lumi_core::config::SpectrumSizeMode::FullWidth),
                ]
            ),
            percent_slider!("默认高度", "重置布局时使用的高度", height_px, 80, 360, 10, 1.0, " px"),
            choice_row!(
                "恢复默认布局",
                "",
                |config, _| config.visualizer.position.is_some() || config.visualizer.size.is_some()
                    || config.visualizer.size_mode != lumi_core::config::SpectrumSizeMode::Standard
                    || config.visualizer.display != "island",
                |config: &mut AppConfig, _, _: bool| {
                    config.visualizer.position = None;
                    config.visualizer.size = None;
                    config.visualizer.size_mode = Default::default();
                    config.visualizer.display = "island".into();
                },
                |_, _, _| true,
                [("恢复默认", false)]
            ),
            section("颜色"),
            choice_row!(
                "频谱配色",
                "切换将清除自定义颜色",
                |config, _| if config.visualizer.color_rgb.is_none() { config.visualizer.palette.as_str() } else { "" },
                |config: &mut AppConfig, _, value| {
                    config.visualizer.palette = value;
                    config.visualizer.color_rgb = None;
                },
                |_, _, _| true,
                [
                    ("HTML 原色", "original"),
                    ("极光棱彩", "prism"),
                    ("自动配色", "auto"),
                    ("晨雾靛蓝", "ice_aurora"),
                    ("琥珀暖金", "warm_twilight"),
                    ("青瓷翠影", "mint_breeze"),
                    ("暮色玫瑰", "violet_mist"),
                ]
            ),
            toggle!("跟随歌曲封面配色", "仅「自动配色」下生效", visualizer.sync_album_color),
        ],
    },
    Tab {
        nav: "任务栏",
        title: "任务栏",
        description: "",
        rows: &[
            toggle!(
                "任务栏美化与增强（关闭一键恢复原生）",
                "关闭后立即撤销外观、隐藏、按钮隐藏、信息组件与手势并恢复原生，同时保留当前方案与规则",
                taskbar.enabled
            ),
            toggle!(
                "Win11 原生透明引擎",
                "推荐开启，遇兼容问题可切回传统模式",
                taskbar.use_win11_tap
            ),
            choices!(
                "在桌面时的任务栏",
                "",
                taskbar.desktop_mode,
                TASKBAR_MODES
            ),
            choices!(
                "窗口最大化时的任务栏",
                "",
                taskbar.maximized_mode,
                TASKBAR_MODES
            ),
            toggle!("智能场景", "关闭后固定使用桌面材质", taskbar.smart_scenes),
            choices!("普通窗口", "", taskbar.window_mode, &[
                ("跟随桌面", "inherit"), ("全透明", "clear"), ("毛玻璃", "blur"),
                ("亚克力", "acrylic"), ("系统默认", "normal"), ("云母", "mica"),
                ("纯色", "solid"), ("渐变", "gradient")
            ]),
            choices!("开始菜单与搜索", "", taskbar.search_mode, TASKBAR_MODES),
            choices!("全屏", "", taskbar.fullscreen_mode, &[
                ("跟随游戏模式", "inherit"), ("全透明", "clear"), ("毛玻璃", "blur"),
                ("亚克力", "acrylic"), ("系统默认", "normal"), ("云母", "mica"),
                ("纯色", "solid"), ("渐变", "gradient")
            ]),
            Row {
                title: "应用与屏幕规则",
                description: "格式：进程名或屏幕=材质，分号分隔",
                control: Control::TaskbarText(binding!(taskbar.rules)),
                presets: false,
            },
            toggle!("自定义着色（透明与亚克力）", "", taskbar.custom_tint),
            Row {
                title: "背景色",
                description: "",
                control: Control::TaskbarText(binding!(taskbar.tint_hex)),
                presets: false,
            },
            slider!("着色不透明度", "", taskbar.tint_opacity, 0, 100, 1, "%", false),
            choices!("隐藏策略", "", taskbar.hide_mode, &[
                ("跟随系统", "system"), ("始终显示", "always"), ("自动隐藏", "auto"),
                ("窗口重叠时", "overlap"), ("窗口最大化时", "maximized"),
                ("全屏时", "fullscreen"), ("按应用隐藏", "app")
            ]),
            slider!("唤醒延迟", "", taskbar.show_delay, 0, 2000, 50, " ms", false),
            slider!("隐藏延迟", "", taskbar.hide_delay, 0, 5000, 50, " ms", false),
            slider!("底边唤醒区域", "", taskbar.wake_edge, 1, 16, 1, " DIP", false),
            toggle!("空白区中键触发", "", taskbar.middle_open),
            toggle!("空白区双击触发", "", taskbar.double_desktop),
            toggle!("空白区滚轮调节音量", "", taskbar.wheel_volume),
            toggle!("空白区 Ctrl + 滚轮切换虚拟桌面", "", taskbar.wheel_desktop),
            toggle!("空白区 Shift + 滚轮调节亮度（DDC/CI）", "", taskbar.wheel_brightness),
            Row {
                title: "按应用隐藏列表",
                description: "",
                control: Control::TaskbarText(binding!(taskbar.hide_apps)),
                presets: false,
            },
            toggle!(
                "隐藏后释放工作区空间",
                "隐藏时释放底部空间给窗口，唤醒或退出还原",
                taskbar.release_workarea
            ),
            choices!("中键动作", "", taskbar.middle_action, &[
                ("打开微光设置", "open_lumi"), ("显示桌面", "show_desktop"),
                ("任务管理器", "task_manager"), ("切换灵动岛", "toggle_island"),
                ("显示/隐藏 Dock", "toggle_dock"), ("切换任务栏美化", "toggle_taskbar"),
                ("静音切换", "mute"), ("播放/暂停", "play_pause")
            ]),
            choices!("双击空白区动作", "", taskbar.double_action, &[
                ("显示桌面", "show_desktop"), ("打开微光设置", "open_lumi"),
                ("任务管理器", "task_manager"), ("切换灵动岛", "toggle_island"),
                ("显示/隐藏 Dock", "toggle_dock"), ("切换任务栏美化", "toggle_taskbar"),
                ("静音切换", "mute"), ("播放/暂停", "play_pause")
            ]),
            toggle!("双击时钟打开日历", "", taskbar.clock_double_click),
            choices!("左下角热角动作", "", taskbar.corner_bl_action, &[
                ("关闭", "none"), ("打开微光设置", "open_lumi"), ("显示桌面", "show_desktop"),
                ("任务管理器", "task_manager"), ("切换灵动岛", "toggle_island"),
                ("显示/隐藏 Dock", "toggle_dock"), ("切换任务栏美化", "toggle_taskbar"),
                ("静音切换", "mute"), ("播放/暂停", "play_pause")
            ]),
            choices!("右下角热角动作", "", taskbar.corner_br_action, &[
                ("关闭", "none"), ("打开微光设置", "open_lumi"), ("显示桌面", "show_desktop"),
                ("任务管理器", "task_manager"), ("切换灵动岛", "toggle_island"),
                ("显示/隐藏 Dock", "toggle_dock"), ("切换任务栏美化", "toggle_taskbar"),
                ("静音切换", "mute"), ("播放/暂停", "play_pause")
            ]),
            toggle!("壁纸自动取色", "", taskbar.wallpaper_tint),
            Row {
                title: "渐变结束色",
                description: "",
                control: Control::TaskbarText(binding!(taskbar.gradient_end_hex)),
                presets: false,
            },
            toggle!("深色 / 浅色模式独立配置", "", taskbar.separate_theme_modes),
            choices!("浅色模式 · 桌面材质", "", taskbar.light_desktop_mode, TASKBAR_MODES_OR_INHERIT),
            choices!("浅色模式 · 最大化材质", "", taskbar.light_maximized_mode, TASKBAR_MODES_OR_INHERIT),
            choices!("鼠标悬停材质", "", taskbar.hover_mode, TASKBAR_MODES_OR_INHERIT),
            toggle!("节能模式自动降级", "", taskbar.battery_saver_downgrade),
            toggle!("远程桌面自动降级", "", taskbar.rdp_downgrade),
            toggle!("隐藏天气 / 小组件按钮", "", taskbar.hide_widgets),
            toggle!("隐藏搜索按钮", "", taskbar.hide_search),
            toggle!("隐藏任务视图按钮", "", taskbar.hide_task_view),
            toggle!(
                "启用任务栏信息组件",
                "空间不足时自动避让隐藏",
                taskbar.info_widget_enabled
            ),
            choices!("显示内容", "", taskbar.info_widget_mode, &[
                ("仅网速", "net"), ("CPU 与内存", "system"), ("网速 + 系统状态", "all")
            ]),
            choices!("显示位置", "", taskbar.info_widget_side, &[
                ("托盘左侧空白区", "right"), ("任务栏左侧空白区", "left")
            ]),
            slider!("刷新间隔", "", taskbar.info_widget_refresh_ms, 500, 5000, 250, " ms", false),
        ],
    },
    Tab {
        nav: "Dock容器",
        title: "Dock容器",
        description: "",
        rows: &[
            toggle!("开启 Dock 容器", "", dock.enabled),
            choice_row!(
                "容器材质",
                "",
                |config, dock| container(config, dock).material.surface(),
                set_dock_material,
                |_, _, _| true,
                [
                    ("纯透明", DockMaterial::Transparent),
                    ("流体毛玻璃", DockMaterial::LiquidGlass),
                    ("哑光云母", DockMaterial::Mica),
                    ("阳极氧化金属", DockMaterial::Metal),
                    ("墨水屏/暖纸", DockMaterial::Paper),
                    ("无界悬浮", DockMaterial::Borderless),
                ]
            ),
            choice_row!(
                "停靠位置",
                "",
                |config, dock| bar(config, dock).edge,
                set_dock_edge,
                |_, _, _| true,
                [
                    ("底部", DockEdge::Bottom),
                    ("顶部", DockEdge::Top),
                    ("左侧", DockEdge::Left),
                    ("右侧", DockEdge::Right),
                    ("自由悬浮", DockEdge::Floating)
                ]
            ),
            dock_slider!(
                "沿边缘位置",
                "0% 靠左上，50% 居中，100% 靠右下",
                bar,
                bar_mut,
                edge_align,
                0,
                100,
                2,
                "%",
                100.0
            ),
            choice_row!(
                "显示方式",
                "自动避让：窗口靠近收起；自动隐藏：鼠标移开收起",
                |config, dock| bar(config, dock).hide_mode,
                set_dock_hide_mode,
                |_, _, _| true,
                [
                    ("桌面常驻", DockHideMode::AlwaysVisible),
                    ("自动避让", DockHideMode::AutoHide),
                    ("自动隐藏", DockHideMode::AlwaysHide)
                ]
            ),
            choice_row!(
                "自动隐藏响应速度",
                "",
                |config, dock| bar(config, dock).auto_hide_speed,
                |config: &mut AppConfig, dock, speed| bar_mut(config, dock).auto_hide_speed = speed,
                |_, _, _| true,
                [
                    ("极速", DockAutoHideSpeed::UltraFast),
                    ("更快", DockAutoHideSpeed::VeryFast),
                    ("快", DockAutoHideSpeed::Fast),
                    ("中", DockAutoHideSpeed::Normal),
                    ("慢", DockAutoHideSpeed::Slow)
                ]
            ),
            Row {
                title: "同屏窗口最大化时收起",
                description: "贴边可从边缘唤出；悬浮在窗口还原后恢复",
                control: Control::Toggle(Binding {
                    read: |config, dock| &bar(config, dock).hide_on_maximized,
                    write: |config, dock| &mut bar_mut(config, dock).hide_on_maximized,
                }),
                presets: false,
            },
            Row {
                title: "智能点击穿透",
                description: "空白处可点击桌面，按住 Alt 拖动 Dock",
                control: Control::Toggle(Binding {
                    read: |config, dock| &bar(config, dock).click_through_gaps,
                    write: |config, dock| &mut bar_mut(config, dock).click_through_gaps,
                }),
                presets: false,
            },
            Row {
                title: "桌面图标避让",
                description: "仅将与 Dock 重叠的桌面图标移至空白网格，不影响窗口最大化与其他交互",
                control: Control::Toggle(Binding {
                    read: |config, dock| &bar(config, dock).reserve_work_area,
                    write: |config, dock| &mut bar_mut(config, dock).reserve_work_area,
                }),
                presets: false,
            },
            Row {
                title: "锁定布局",
                description: "禁止拖动、缩放和编辑，仍可点击启动",
                control: Control::Toggle(Binding {
                    read: |config, dock| &bar(config, dock).locked,
                    write: |config, dock| &mut bar_mut(config, dock).locked,
                }),
                presets: false,
            },
            Row {
                title: "断屏时临时移至主屏",
                description: "",
                control: Control::Toggle(Binding {
                    read: |config, dock| &bar(config, dock).fallback_primary,
                    write: |config, dock| &mut bar_mut(config, dock).fallback_primary,
                }),
                presets: false,
            },
            dock_slider!(
                "图标大小",
                "",
                bar,
                bar_mut,
                icon_size,
                24,
                80,
                2,
                " 像素",
                1.0
            ),
            Row {
                title: "每行图标数（列数）",
                description: "设为 0 按图标数自动伸缩",
                control: Control::Slider(Slider {
                    binding: SliderBinding::DockColumns,
                    min: 0,
                    max: 24,
                    step: 1,
                    unit: " 列",
                }),
                presets: false,
            },
            Row {
                title: "网格行数",
                description: "",
                control: Control::Slider(Slider {
                    binding: SliderBinding::DockRows,
                    min: 1,
                    max: 12,
                    step: 1,
                    unit: " 行",
                }),
                presets: false,
            },
            dock_slider!(
                "鼠标悬停放大",
                "",
                bar,
                bar_mut,
                magnification,
                100,
                200,
                5,
                "%",
                100.0
            ),
            dock_slider!(
                "离屏幕边缘距离",
                "",
                bar,
                bar_mut,
                offset,
                0,
                96,
                2,
                " 像素",
                1.0
            ),
            dock_slider!(
                "背景透明度",
                "",
                container,
                container_mut,
                opacity,
                0,
                100,
                2,
                "%",
                100.0
            ),
            dock_slider!(
                "毛玻璃模糊",
                "",
                container,
                container_mut,
                glass,
                0,
                100,
                5,
                "%",
                100.0
            ),
            dock_slider!(
                "背景圆角",
                "",
                container,
                container_mut,
                corner_radius,
                0,
                48,
                2,
                " 像素",
                1.0
            ),
            dock_slider!(
                "图标间距",
                "",
                container,
                container_mut,
                spacing,
                0,
                32,
                2,
                " 像素",
                1.0
            ),
            Row {
                title: "图标底部倒影",
                description: "仅单行模式生效",
                control: Control::Toggle(Binding {
                    read: |config, dock| &container(config, dock).reflection,
                    write: |config, dock| &mut container_mut(config, dock).reflection,
                }),
                presets: false,
            },
            Row {
                title: "悬浮显示软件名称",
                description: "鼠标移到应用图标上时显示名称，移开后隐藏",
                control: Control::Toggle(Binding {
                    read: |config, dock| &bar(config, dock).show_hover_name,
                    write: |config, dock| &mut bar_mut(config, dock).show_hover_name,
                }),
                presets: false,
            },
            Row {
                title: "显示图标文件名",
                description: "",
                control: Control::Toggle(Binding {
                    read: |config, dock| &bar(config, dock).show_labels,
                    write: |config, dock| &mut bar_mut(config, dock).show_labels,
                }),
                presets: false,
            },
            Row {
                title: "统一图标玻璃底板",
                description: "为第三方应用图标自动包裹统一圆角玻璃底板，消除图标风格割裂",
                control: Control::Toggle(Binding {
                    read: |config, dock| &container(config, dock).icon_glass_badge,
                    write: |config, dock| &mut container_mut(config, dock).icon_glass_badge,
                }),
                presets: false,
            },
            Row {
                title: "实时背景毛玻璃",
                description: "配合「桌面美学 → 真·实时背景毛玻璃」呈现物理级底层模糊效果",
                control: Control::Toggle(Binding {
                    read: |config, dock| &container(config, dock).real_backdrop_blur,
                    write: |config, dock| &mut container_mut(config, dock).real_backdrop_blur,
                }),
                presets: false,
            },
            choice_row!(
                "边缘提示样式",
                "",
                |config, dock| bar(config, dock).edge_hint_style,
                set_dock_edge_hint_style,
                |config, dock, _| {
                    let dock = bar(config, dock);
                    dock.edge_hint
                        && (dock.edge != DockEdge::Floating || dock.hide_mode != DockHideMode::AlwaysVisible)
                },
                [
                    ("液态棱镜胶囊", DockEdgeHintStyle::Capsule),
                    ("极光微光带", DockEdgeHintStyle::Aurora),
                    ("呼吸光点阵", DockEdgeHintStyle::Dots),
                    ("月牙磁吸耳翼", DockEdgeHintStyle::Crescent),
                    ("棱镜流光针", DockEdgeHintStyle::Needle),
                    ("自适应反色细轨", DockEdgeHintStyle::Hairline),
                ]
            ),
            choice_row!(
                "边缘提示主题色",
                "",
                |config, dock| bar(config, dock).edge_hint_color,
                |config, dock, color| bar_mut(config, dock).edge_hint_color = color,
                |config, dock, _| {
                    let dock = bar(config, dock);
                    dock.edge_hint
                        && (dock.edge != DockEdge::Floating || dock.hide_mode != DockHideMode::AlwaysVisible)
                },
                [
                    ("自动冷白", DockEdgeHintColor::White),
                    ("极光青蓝", DockEdgeHintColor::Cyan),
                    ("琥珀暖金", DockEdgeHintColor::Amber),
                    ("虹彩紫粉", DockEdgeHintColor::Prism),
                ]
            ),
            dock_slider!(
                "提示条长度",
                "",
                bar,
                bar_mut,
                edge_hint_length,
                40,
                180,
                2,
                " px",
                1.0
            ),
            dock_slider!(
                "提示条厚度",
                "",
                bar,
                bar_mut,
                edge_hint_thickness,
                15,
                80,
                5,
                "tenths_px",
                10.0
            ),
            dock_slider!(
                "提示条贴边距离",
                "",
                bar,
                bar_mut,
                edge_hint_offset,
                0,
                12,
                1,
                " px",
                1.0
            ),
            dock_slider!(
                "提示条常态透明度",
                "",
                bar,
                bar_mut,
                edge_hint_idle_opacity,
                5,
                80,
                5,
                "%",
                100.0
            ),
            Row {
                title: "启用桌面联动",
                description: "将桌面新增的快捷方式与文件动态同步到当前 Dock",
                control: Control::Toggle(Binding {
                    read: |config, dock| &desktop_sync(config, dock).enabled,
                    write: |config, dock| &mut desktop_sync_mut(config, dock).enabled,
                }),
                presets: false,
            },
            choice_row!(
                "同步模式",
                "",
                |config, dock| desktop_sync(config, dock).mode,
                |config, dock, mode| desktop_sync_mut(config, dock).mode = mode,
                |config, dock, _| desktop_sync(config, dock).enabled,
                [
                    ("新增收件箱", DockDesktopSyncMode::Inbox),
                    ("实时镜像", DockDesktopSyncMode::Mirror),
                ]
            ),
            Row {
                title: "包含公共桌面",
                description: "同时监听公共桌面（软件安装器常在此创建快捷方式）",
                control: Control::Toggle(Binding {
                    read: |config, dock| &desktop_sync(config, dock).include_public_desktop,
                    write: |config, dock| &mut desktop_sync_mut(config, dock).include_public_desktop,
                }),
                presets: false,
            },
            Row {
                title: "最大展示数量",
                description: "超出上限时在末尾自动附带「全部桌面文件」栈",
                control: Control::Slider(Slider {
                    binding: SliderBinding::Integer(Binding {
                        read: |config, dock| &desktop_sync(config, dock).max_items,
                        write: |config, dock| &mut desktop_sync_mut(config, dock).max_items,
                    }),
                    min: 1,
                    max: 24,
                    step: 1,
                    unit: " 个",
                }),
                presets: false,
            },
        ],
    },
    Tab {
        nav: "音频快捷键",
        title: "音频设备与快捷键",
        description: "设置显示设备与音频切换快捷键；所有全局快捷键也可在「智脑 → 快捷键」统一管理",
        rows: &[
            Row {
                title: "切换播放设备快捷键",
                description: "",
                control: Control::Hotkey(binding!(audio.hotkey_cycle_output)),
                presets: false,
            },
            Row {
                title: "切换麦克风快捷键",
                description: "",
                control: Control::Hotkey(binding!(audio.hotkey_cycle_input)),
                presets: false,
            },
        ],
    },
    Tab {
        nav: "蓝牙与外设",
        title: "蓝牙与无线外设",
        description: "",
        rows: &[
            section("监控配置"),
            toggle!(
                "无线外设电量监控",
                "",
                devices.enabled
            ),
            slider!(
                "外设轮询间隔",
                "",
                devices.poll_interval_secs,
                60,
                600,
                30,
                "秒",
                false
            ),
            slider!(
                "低电量告警阈值",
                "",
                devices.low_battery_threshold,
                5,
                50,
                5,
                "%",
                false
            ),
            toggle!("显示离线外设", "", devices.show_offline_devices),
            toggle!("真无线耳机分项电量", "", devices.show_earbuds_detail),
        ],
    },
    Tab {
        nav: "伴侣与天气",
        title: "伴侣与天气",
        description: "",
        rows: &[
            section("天气"),
            toggle!("显示天气与扩展页", "", island.show_overview_tab),
            toggle!("天气监控", "", weather.enabled),
            slider!("天气刷新间隔", "", weather.refresh_interval_mins, 10, 120, 10, "分钟", false),
        ],
    },
    Tab {
        nav: "待办与邮箱",
        title: "待办与邮箱",
        description: "",
        rows: &[
            section("待办与置物"),
            toggle!("剪贴板历史记录", "仅本机保留最近 30 条记录", clipboard.enabled),
            section("天气"),
            toggle!("显示天气与扩展页", "", island.show_overview_tab),
            toggle!("天气监控", "", weather.enabled),
            slider!("天气刷新间隔", "", weather.refresh_interval_mins, 10, 120, 10, " 分钟", false),
            section("邮箱监控与整理"),
            toggle!(
                "后台邮箱验证码监控",
                "",
                mail.enabled
            ),
            toggle!("仅提醒验证码", "", mail.otp_only_notify),
            toggle!(
                "同步邮件操作到邮箱",
                "已读/删除同步至 IMAP，关闭仅本机生效",
                mail.sync_actions
            ),
            toggle!(
                "复制验证码后自动标为已读",
                "",
                mail.otp_auto_mark_seen
            ),
            toggle!(
                "同时监测垃圾箱验证码",
                "同时扫描 Junk/Spam 防止误判漏收",
                mail.scan_junk
            ),
            slider!(
                "验证码自动遮罩时间",
                "邮件标注更短有效期时优先采用",
                mail.otp_auto_hide_secs,
                15,
                180,
                15,
                "秒",
                false
            ),
            slider!(
                "后台检查间隔",
                "",
                mail.poll_interval_secs,
                30,
                300,
                30,
                "秒",
                false
            ),
        ],
    },
    Tab {
        nav: "额度监控",
        title: "额度监控 · AI 额度与数据源",
        description: "",
        rows: &[
            toggle!(
                "AI 额度监控",
                "",
                quota.enabled
            ),
            toggle!(
                "显示剩余额度",
                "",
                quota.show_remaining
            ),
            slider!(
                "AI 额度轮询间隔",
                "",
                quota.poll_interval_secs,
                60,
                900,
                60,
                "秒",
                false
            ),
        ],
    },
    Tab {
        nav: "扩展与程序",
        title: "扩展与程序",
        description: "",
        rows: &[
            section("程序"),
            toggle!(
                "开机自动启动",
                "",
                general.autostart
            ),
            toggle!(
                "高优先级提前自启",
                "需开启自启，通过计划任务提前启动（可能请求管理员权限）",
                general.autostart_high_priority
            ),
            toggle!(
                "防截屏与录屏保护",
                "",
                general.exclude_from_capture
            ),
            toggle!(
                "OLED 屏幕防烧屏",
                "",
                general.oled_pixel_shift
            ),
            toggle!(
                "全屏游戏时暂停动画",
                "",
                general.game_mode_suspend
            ),
            toggle!(
                "跟随 Windows 系统代理",
                "未设代理时直连；运行中插件需重启生效",
                general.follow_system_proxy
            ),
            section("扩展联动"),
            toggle!(
                "开启扩展联动",
                "",
                plugins.enabled
            ),
            toggle!(
                "本机程序联动通道",
                "通过 Named Pipe 接收本机工具通知",
                plugins.pipe_server
            ),
            toggle!(
                "浏览器网页音乐同步",
                "",
                plugins.wnp_enabled
            ),
            choice_row!(
                "网页音乐同步端口",
                "需与浏览器扩展端口一致，默认 8974",
                |config, _| config.plugins.wnp_port,
                |config: &mut AppConfig, _, value| config.plugins.wnp_port = value,
                |_, _, _| true,
                [
                    ("8974 (默认)", 8974_u16),
                    ("8975", 8975_u16),
                    ("9000", 9000_u16),
                    ("9863", 9863_u16)
                ]
            ),
            section("数据与维护"),
            Row {
                title: "数据目录",
                description: "主配置、账号密钥与扩展安装目录",
                control: Control::StorageDirectory(lumi_core::storage_paths::StorageKind::Data),
                presets: false,
            },
            Row {
                title: "下载目录",
                description: "插件包、主程序更新包与默认下载位置",
                control: Control::StorageDirectory(lumi_core::storage_paths::StorageKind::Download),
                presets: false,
            },
            Row {
                title: "缓存目录",
                description: "插件图标、天气、气泡语料与导入断点缓存",
                control: Control::StorageDirectory(lumi_core::storage_paths::StorageKind::Cache),
                presets: false,
            },
            Row {
                title: "模型目录",
                description: "后续按需下载的本地模型统一存放位置",
                control: Control::StorageDirectory(lumi_core::storage_paths::StorageKind::Models),
                presets: false,
            },
            Row {
                title: "查看运行日志",
                description: "",
                control: Control::OpenDiagnostics,
                presets: false,
            },
            Row {
                title: "设备监听查看",
                description: "",
                control: Control::OpenDeviceAudit,
                presets: false,
            },
            Row {
                title: "恢复全部主配置默认",
                description: "",
                control: Control::ResetAll,
                presets: false,
            },
            Row {
                title: concat!("Lumi 微光 v", env!("LUMI_APP_VERSION")),
                description: "",
                control: Control::Info,
                presets: false,
            },
        ],
    },
    Tab {
        nav: "扩展中心",
        title: "扩展中心",
        description: "",
        rows: &[],
    },
    // 所有主动声明侧边栏的插件共用此页，具体身份由插件 ID 决定。
    Tab {
        nav: "插件设置",
        title: "插件设置",
        description: "",
        rows: &[],
    },
    Tab {
        nav: "AI 调度",
        title: "AI 调度",
        description: "管理模型渠道和功能分配",
        rows: &[],
    },
    Tab {
        nav: "人格管理",
        title: "人格管理",
        description: "切换、创建和管理人格及插件共享权限",
        rows: &[],
    },
    Tab {
        nav: "快捷键",
        title: "快捷键",
        description: "统一管理核心功能与插件的全局快捷键，保存后立即生效",
        rows: &[
            section("核心快捷键"),
            Row {
                title: "唤起陪伴聊天",
                description: "在任意窗口按下组合键，快速打开或切回 1 对 1 陪伴聊天窗口（默认 Alt+L）",
                control: Control::Hotkey(binding!(general.hotkey_open_chat)),
                presets: false,
            },
            Row {
                title: "切换播放设备",
                description: "按下组合键循环切换默认输出设备（默认 Alt+1）",
                control: Control::Hotkey(binding!(audio.hotkey_cycle_output)),
                presets: false,
            },
            Row {
                title: "切换录制设备",
                description: "按下组合键循环切换默认输入设备（默认 Alt+2）",
                control: Control::Hotkey(binding!(audio.hotkey_cycle_input)),
                presets: false,
            },
        ],
    },
    Tab {
        nav: "桌面小组件",
        title: "桌面小组件 · 自由桌面画布",
        description: "挂载在桌面壁纸层的零 WebView 原生小组件，关闭即释放资源，全屏游戏自动暂停",
        rows: &[
            section("基础设置"),
            toggle!(
                "开启桌面小组件",
                "按需在桌面壁纸层渲染时钟、音乐唱片、硬件仪表盘与倒数日卡片",
                widgets.enabled
            ),
            choices!(
                "显示屏幕",
                "",
                widgets.monitor,
                &[("主屏", "primary"), ("副屏", "secondary")]
            ),
            toggle!(
                "全屏游戏时暂停渲染",
                "检测到全屏窗口时自动隐藏并停止提交渲染帧",
                widgets.fullscreen_pause
            ),
            section("艺术桌面时钟"),
            toggle!("显示桌面时钟", "", widgets.clock_enabled),
            choices!(
                "时钟风格",
                "",
                widgets.clock_style,
                &[
                    ("极简大字", "minimal_typo"),
                    ("翻页双卡", "flip_card"),
                    ("玻璃胶囊", "glass_pill"),
                    ("现代时钟", "modern"),
                    ("衬线时钟", "serif")
                ]
            ),
            slider!("时钟水平位置", "", widgets.clock_x_pct, 8, 92, 2, "%", false),
            slider!("时钟垂直位置", "", widgets.clock_y_pct, 8, 92, 2, "%", false),
            slider!("时钟缩放比例", "", widgets.clock_scale, 70, 160, 5, "%", false),
            toggle!("显示秒数", "", widgets.clock_show_seconds),
            toggle!("显示日期与星期", "", widgets.clock_show_date),
            section("桌面音乐唱片卡片"),
            toggle!(
                "显示音乐唱片卡片",
                "实时同步正在播放的歌曲信息、专辑配色与音频律动",
                widgets.lyric_card_enabled
            ),
            slider!("唱片卡水平位置", "", widgets.lyric_card_x_pct, 10, 90, 2, "%", false),
            slider!("唱片卡垂直位置", "", widgets.lyric_card_y_pct, 10, 90, 2, "%", false),
            section("玻璃硬件仪表盘"),
            toggle!(
                "显示 CPU 与内存仪表盘",
                "原生接口低频采样，每 2 秒更新一次",
                widgets.system_ring_enabled
            ),
            slider!("仪表盘水平位置", "", widgets.system_ring_x_pct, 10, 90, 2, "%", false),
            slider!("仪表盘垂直位置", "", widgets.system_ring_y_pct, 10, 90, 2, "%", false),
            section("极简倒数日与便签"),
            toggle!("显示倒数日卡片", "", widgets.countdown_enabled),
            slider!("倒数日水平位置", "", widgets.countdown_x_pct, 10, 90, 2, "%", false),
            slider!("倒数日垂直位置", "", widgets.countdown_y_pct, 10, 90, 2, "%", false),
            section("陪伴聊天卡片"),
            toggle!(
                "显示陪伴聊天卡片",
                "在桌面壁纸层展示当前陪伴人格与最新寄语，自动联动主题材质与全屏暂停",
                widgets.companion_enabled
            ),
            section("独立桌面歌词组件"),
            toggle!(
                "显示独立桌面歌词组件",
                "在桌面编辑器中选择卡片外观和歌词效果",
                widgets.lyrics_widget_enabled
            ),
            toggle!(
                "显示音乐播控栏",
                "仅独立桌面歌词组件支持，默认关闭",
                widgets.lyrics_widget_show_controls
            ),
            choices!(
                "歌词组件样式",
                "",
                widgets.lyrics_widget_style,
                &[
                    ("经典双行交错", "dual"),
                    ("极简聚焦", "focus"),
                    ("流体滚动", "fluid"),
                    ("动感逐词弹跳", "kinetic"),
                    ("杂志竖排诗笺", "editorial"),
                    ("黑胶音轨胶囊", "vinyl_ribbon"),
                    ("电影字幕遮幅", "cinema"),
                    ("打字机", "typewriter"),
                    ("聚光词", "spotlight"),
                    ("阶梯", "staircase"),
                ]
            ),
        ],
    },
    Tab {
        nav: "桌面美学",
        title: "桌面美学 · 材质与环境联动",
        description: "统一控制物理级真背景玻璃、Liquid Glass 折射高光、桌面图标收纳与微氛围粒子",
        rows: &[
            section("物理级玻璃材质"),
            toggle!(
                "真·实时背景毛玻璃",
                "启用 Windows 合成器级实时背景模糊，让 Dock 等浮窗透出真实底层模糊",
                aesthetics.real_backdrop_blur
            ),
            toggle!(
                "Liquid Glass 边缘折射高光",
                "为玻璃容器叠加顶边镜面高光与底边微色散折射描边",
                aesthetics.glass_refraction
            ),
            slider!(
                "背景毛玻璃强度",
                "",
                aesthetics.glass_blur_strength,
                10,
                100,
                2,
                "%",
                false
            ),
            section("环境联动与系统收纳"),
            toggle!(
                "壁纸环境美学联动",
                "联动任务栏壁纸取色与组件色彩基调，保持全桌面统一视觉",
                aesthetics.ambient_color_sync
            ),
            toggle!(
                "昼夜自动深浅切换",
                "07:00–19:00 自动偏向浅色通透，夜间切换深色护眼氛围",
                aesthetics.auto_day_night_theme
            ),
            toggle!(
                "一键隐藏 Windows 原生桌面图标",
                "保持桌面极致纯净；关闭开关或退出 Lumi 时自动 100% 恢复显示",
                aesthetics.hide_desktop_icons
            ),
            toggle!(
                "系统音量/状态灵动岛提示",
                "音量、大小写与电源状态变化时由灵动岛统一视觉反馈",
                aesthetics.osd_takeover_volume_brightness
            ),
            choices!(
                "桌面微氛围粒子",
                "低功耗原生绘制，全屏应用或游戏时自动暂停",
                aesthetics.ambient_particles,
                &[
                    ("关闭", "off"),
                    ("跟随天气", "auto_weather"),
                    ("细雨", "rain"),
                    ("飘雪", "snow"),
                    ("樱花", "sakura"),
                    ("萤火虫", "fireflies")
                ]
            ),
        ],
    },
    Tab {
        nav: "轻语",
        title: "轻语",
        description: "",
        rows: &[],
    },
    Tab {
        nav: "桌面歌词",
        title: "桌面歌词",
        description: "",
        rows: &[
            toggle!(
                "开启桌面歌词",
                "纯歌词展示，不包含任何播放控制按钮",
                lyrics.enabled
            ),
            choices!(
                "挂载层级",
                "悬浮置顶盖在窗口上方；桌面背景层位于工作窗口之下",
                lyrics.layer,
                &[("悬浮置顶", "floating"), ("桌面背景层", "background")]
            ),
            choices!(
                "歌词设计",
                "",
                lyrics.style,
                &[
                    ("经典双行交错", "dual"),
                    ("极简聚焦", "focus"),
                    ("流体滚动", "fluid"),
                    ("动感逐词弹跳", "kinetic"),
                    ("杂志竖排诗笺", "editorial"),
                    ("黑胶音轨胶囊", "vinyl_ribbon"),
                    ("电影字幕遮幅", "cinema"),
                ]
            ),
            choices!(
                "动效模式",
                "",
                lyrics.render_mode,
                &[("逐字长音 (.yrc)", "yrc"), ("逐行渐显 (.lrc)", "lrc")]
            ),
            toggle!("双语译文", "", lyrics.show_translation),
            toggle!(
                "鼠标穿透锁定",
                "开启后不误触下层窗口，按住 Alt 可临时解锁",
                lyrics.click_through
            ),
            toggle!(
                "悬浮鼠标避让",
                "仅悬浮置顶层级可用，鼠标经过平滑淡出，按住 Alt 暂停避让",
                lyrics.hover_dodge
            ),
            choices!(
                "对齐方式",
                "",
                lyrics.align,
                &[("左对齐", "left"), ("居中", "center"), ("右对齐", "right")]
            ),
            slider!("基准字号", "", lyrics.font_size, 16, 38, 1, " px", false),
            Row {
                title: "整体不透明度",
                description: "",
                control: Control::Slider(Slider {
                    binding: SliderBinding::Decimal(binding!(lyrics.opacity), 100.0),
                    min: 25,
                    max: 100,
                    step: 1,
                    unit: "%",
                }),
                presets: false,
            },
            choices!(
                "对齐锚点",
                "",
                lyrics.anchor,
                &[
                    ("自由悬浮", "floating"),
                    ("任务栏上方", "above_taskbar"),
                    ("屏幕底部", "screen_bottom"),
                    ("居中", "center"),
                ]
            ),
            choices!(
                "铺展宽度",
                "",
                lyrics.width_mode,
                &[("标准", "standard"), ("半宽", "half"), ("全宽", "full")]
            ),
            toggle!(
                "解锁布局拖拽",
                "仅在「自由悬浮 + 标准宽度」下可拖动缩放（8px 网格吸附）",
                lyrics.drag_unlocked
            ),
            choices!(
                "明暗策略",
                "",
                lyrics.theme_mode,
                &[
                    ("自动（跟随壁纸）", "auto"),
                    ("深色", "dark"),
                    ("浅色", "light"),
                ]
            ),
            toggle!("全屏自动隐退", "", lyrics.pause_fullscreen),
            toggle!("电池省电降帧", "", lyrics.battery_saver),
            toggle!(
                "同步到其他屏幕",
                "在所有屏幕显示歌词，拖动原窗口可记住所在屏幕",
                lyrics.mirror
            ),
        ],
    },
];

pub(super) const PRESETS: [(&str, u32); 4] = [
    ("极速 150ms", 150),
    ("灵敏 200ms", 200),
    ("标准 260ms", 260),
    ("舒缓 380ms", 380),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn island_size_controls_apply_presets_and_preserve_custom_dimensions() {
        let mut config = AppConfig::default();
        let page = &TABS[ISLAND_LOOK_TAB];
        let control = |title| &page.rows.iter().find(|row| row.title == title).unwrap().control;
        let Control::Choices(size) = control("展开尺寸") else { panic!("expected size presets"); };
        let Control::Slider(width) = control("展开宽度") else { panic!("expected width slider"); };
        let Control::Slider(height) = control("展开高度") else { panic!("expected height slider"); };

        (size.write)(&mut config, 0, 1);
        assert_eq!([width.read(&config, 0), height.read(&config, 0)], [680, 344]);
        (size.write)(&mut config, 0, 2);
        assert_eq!([width.read(&config, 0), height.read(&config, 0)], [820, 400]);
        width.write(&mut config, 0, 800);
        assert_eq!((size.selected)(&config, 0), Some(3));
        assert_eq!(config.island.expanded_dimensions(), [800, 400]);
        (size.write)(&mut config, 0, 0);
        (size.write)(&mut config, 0, 3);
        assert_eq!(config.island.expanded_dimensions(), [800, 400]);

        page.reset(&mut config, 0);
        assert_eq!(config.island, Island::default());
    }

    #[test]
    fn island_typography_and_robot_padding_controls_roundtrip_and_reset() {
        let mut config = AppConfig::default();
        let page = &TABS[ISLAND_LOOK_TAB];
        let control = |title| &page.rows.iter().find(|row| row.title == title).unwrap().control;
        let Control::Choices(font) = control("灵动岛字体") else { panic!("expected font choices"); };
        let Control::Slider(font_size) = control("缩略态字号") else { panic!("expected font size slider"); };
        let Control::Slider(pad_left) = control("表情左间距") else { panic!("expected left padding slider"); };
        let Control::Slider(pad_right) = control("表情右间距") else { panic!("expected right padding slider"); };

        (font.write)(&mut config, 0, 2);
        font_size.write(&mut config, 0, 14);
        pad_left.write(&mut config, 0, 22);
        pad_right.write(&mut config, 0, 8);
        assert_eq!(config.island.font_family, "yahei");
        assert_eq!(config.island.compact_font_size, 14);
        assert_eq!(config.island.robot_padding_left, 22);
        assert_eq!(config.island.robot_padding_right, 8);

        page.reset(&mut config, 0);
        assert_eq!(config.island, Island::default());
    }

    #[test]
    fn program_proxy_defaults_to_system_and_resets() {
        let mut config = AppConfig::default();
        let row = TABS[PROGRAM_TAB].rows.iter().find(|r| r.title == "跟随 Windows 系统代理").unwrap();
        let Control::Toggle(proxy) = &row.control else { panic!("expected proxy toggle") };
        assert!(*proxy.read(&config, 0));
        proxy.write(&mut config, 0, false);
        assert!(!config.general.follow_system_proxy);
        reset_tab(PROGRAM_TAB, &mut config, 0);
        assert!(*proxy.read(&config, 0));
    }

    #[test]
    fn program_page_edits_autostart_and_resets_it_independently_of_taskbar() {
        let mut config = AppConfig::default();
        let program = PROGRAM_TAB;
        let Control::Toggle(autostart) = &TABS[program].rows[1].control else {
            panic!("expected the program page's autostart toggle");
        };
        let Control::Toggle(high_priority) = &TABS[program].rows[2].control else {
            panic!("expected the program page's high-priority autostart toggle");
        };
        autostart.write(&mut config, 0, true);
        high_priority.write(&mut config, 0, true);
        reset_tab(3, &mut config, 0);
        assert!(config.general.autostart);
        assert!(config.general.autostart_high_priority);
        assert!(*autostart.read(&config, 0));
        assert!(*high_priority.read(&config, 0));

        config.taskbar.enabled = !AppConfig::default().taskbar.enabled;
        let taskbar = config.taskbar.clone();
        reset_tab(program, &mut config, 0);
        assert!(!config.general.autostart);
        assert!(!config.general.autostart_high_priority);
        assert_eq!(config.taskbar, taskbar);
    }

    #[test]
    fn island_interaction_setting_can_disable_auto_avoidance() {
        let tab = TABS.iter().position(|tab| tab.nav == "灵动岛交互").unwrap();
        let row = TABS[tab].rows.iter().find(|row| row.title == "自动避让").unwrap();
        let Control::Toggle(binding) = &row.control else {
            panic!("expected auto avoidance toggle");
        };
        let mut config = AppConfig::default();
        assert!(*binding.read(&config, 0));
        binding.write(&mut config, 0, false);
        assert!(!config.island.auto_avoidance);
        reset_tab(tab, &mut config, 0);
        assert!(config.island.auto_avoidance);
    }

    #[test]
    fn island_motion_controls_match_the_slint_rows() {
        let rows = TABS[0].rows;
        let mut config = AppConfig::default();
        let Control::Choices(policy) = &rows[4].control else { panic!("missing foreground policy") };
        let Control::Toggle(avoidance) = &rows[5].control else { panic!("missing avoidance toggle") };
        let Control::Toggle(squeeze) = &rows[6].control else { panic!("missing squeeze toggle") };
        let Control::Choices(expression) = &rows[7].control else { panic!("missing squeeze expressions") };
        let Control::Slider(thickness) = &rows[8].control else { panic!("missing squeeze thickness") };
        let Control::Choices(entrance) = &rows[9].control else { panic!("missing entrance choices") };

        (policy.write)(&mut config, 0, 0);
        avoidance.write(&mut config, 0, false);
        squeeze.write(&mut config, 0, true);
        assert!(config.island.foreground_squeeze_enabled());
        assert!(!config.island.auto_avoidance);
        assert_eq!(expression.labels[0], "自动");
        thickness.write(&mut config, 0, 12);
        assert_eq!(config.island.squeeze_thickness, 12);
        assert_eq!(entrance.labels[0], "机器人拉出");
        let Control::Toggle(music) = &rows[10].control else { panic!("missing music toggle") };
        assert!(!config.island.switch_to_music_when_expanded);
        music.write(&mut config, 0, true);
        assert!(config.island.switch_to_music_when_expanded);
        let Control::Toggle(reactions) = &rows[11].control else { panic!() };
        let Control::Slider(devices) = &rows[12].control else { panic!() };
        reactions.write(&mut config, 0, false);
        devices.write(&mut config, 0, 2);
        assert!(!config.island.salary_reactions);
        assert_eq!(config.island.companion_device_limit, 2);
        let Control::Toggle(compare) = &rows[13].control else { panic!() };
        compare.write(&mut config, 0, false);
        assert!(!config.island.compare_quota_windows);
        let Control::Toggle(shelf) = &rows[14].control else { panic!() };
        shelf.write(&mut config, 0, false);
        assert!(!config.island.companion_shelf);
        let Control::Toggle(nav) = &rows[15].control else { panic!() };
        assert_eq!(config.island.expanded_dimensions(), [520, 280]);
        let Control::Toggle(quick) = &rows[16].control else { panic!() };
        quick.write(&mut config, 0, false);
        assert!(!config.island.quick_music_controls);
        nav.write(&mut config, 0, false);
        assert_eq!(config.island.expanded_dimensions(), [512, 236]);
        (policy.write)(&mut config, 0, 1);
        assert!(!config.island.foreground_squeeze_enabled());
    }

    #[test]
    fn dock_hide_modes_support_always_visible_smart_dodge_and_always_hide() {
        let mut config = AppConfig::default();
        set_dock_edge(&mut config, 0, DockEdge::Floating);

        let Control::Choices(choices) = &TABS[DOCK_TAB].rows[4].control else {
            panic!("expected Dock hide modes");
        };
        assert!((choices.enabled)(&config, 0, 0));
        assert!((choices.enabled)(&config, 0, 1));
        assert!((choices.enabled)(&config, 0, 2));
        (choices.write)(&mut config, 0, 1);
        assert_eq!((choices.selected)(&config, 0), Some(1));
        assert_eq!(bar(&config, 0).hide_mode, DockHideMode::AutoHide);
        (choices.write)(&mut config, 0, 2);
        assert_eq!((choices.selected)(&config, 0), Some(2));
        assert_eq!(bar(&config, 0).hide_mode, DockHideMode::AlwaysHide);
        set_dock_edge(&mut config, 0, DockEdge::Left);
        assert_eq!(bar(&config, 0).hide_mode, DockHideMode::AlwaysHide);

        let speed = TABS[DOCK_TAB].rows.iter().find(|row| row.title == "自动隐藏响应速度").unwrap();
        let Control::Choices(speed) = &speed.control else {
            panic!("expected Dock speed choices");
        };
        assert_eq!((speed.selected)(&config, 0), Some(1));
        assert_eq!(speed.labels, ["极速", "更快", "快", "中", "慢"]);
        for (index, preset) in [
            DockAutoHideSpeed::UltraFast,
            DockAutoHideSpeed::VeryFast,
            DockAutoHideSpeed::Fast,
            DockAutoHideSpeed::Normal,
            DockAutoHideSpeed::Slow,
        ].into_iter().enumerate() {
            (speed.write)(&mut config, 0, index);
            assert_eq!(bar(&config, 0).auto_hide_speed, preset);
            assert_eq!((speed.selected)(&config, 0), Some(index));
        }
    }

    #[test]
    fn missing_dock_bar_and_container_are_initialized_by_edits() {
        let mut config = AppConfig::default();
        config.dock.bars.clear();
        assert_eq!(bar(&config, 0).icon_size, DEFAULT_DOCK.bars[0].icon_size);
        assert!(config.dock.bars.is_empty());
        set_dock_edge(&mut config, 0, DockEdge::Floating);
        assert_eq!(config.dock.bars[0].edge, DockEdge::Floating);

        config.dock.bars[0].containers.clear();
        let row = TABS[DOCK_TAB].rows.iter().find(|row| row.title == "背景透明度").unwrap();
        let Control::Slider(opacity) = &row.control else {
            panic!("expected opacity slider")
        };
        assert_eq!(opacity.read(&config, 0), 0);
        opacity.write(&mut config, 0, 70);
        assert_eq!(config.dock.bars[0].containers[0].opacity, 0.7);
        assert_eq!(config.dock.bars[0].edge, DockEdge::Floating);
    }

    #[test]
    fn selected_dock_uses_fixed_slots_reflection_and_zero_opacity() {
        let mut config = AppConfig::default();
        config.dock.bars.push(DockBarConfig {
            id: "dock-2".into(),
            ..Default::default()
        });
        let control = |title| &TABS[DOCK_TAB].rows.iter().find(|row| row.title == title).unwrap().control;
        let Control::Slider(cols) = control("每行图标数（列数）") else {
            panic!("missing columns")
        };
        let Control::Slider(grid_rows) = control("网格行数") else {
            panic!("missing rows")
        };
        let Control::Slider(opacity) = control("背景透明度") else {
            panic!("missing opacity")
        };
        let Control::Toggle(reflection) = control("图标底部倒影") else {
            panic!("missing reflection")
        };
        let Control::Toggle(show_labels) = control("显示图标文件名") else {
            panic!("missing show_labels")
        };
        let first_bar = config.dock.bars[0].clone();
        cols.write(&mut config, 1, 24);
        assert_eq!(container(&config, 1).columns, Some(24));
        cols.write(&mut config, 1, 0);
        assert_eq!(container(&config, 1).columns, None);
        grid_rows.write(&mut config, 1, 3);
        assert_eq!(container(&config, 1).rows, 3);
        opacity.write(&mut config, 1, 80);
        opacity.write(&mut config, 1, 0);
        reflection.write(&mut config, 1, false);
        let Control::Toggle(hover_name) = control("悬浮显示软件名称") else {
            panic!("missing hover name toggle")
        };
        assert!(bar(&config, 1).show_hover_name);
        hover_name.write(&mut config, 1, false);
        show_labels.write(&mut config, 1, true);
        assert!(!bar(&config, 1).show_hover_name);
        assert_eq!(container(&config, 1).opacity, 0.0);
        assert!(!container(&config, 1).reflection);
        assert!(bar(&config, 1).show_labels);
        assert_eq!(first_bar, config.dock.bars[0]);
    }

    #[test]
    fn dock_lock_and_fallback_are_per_bar() {
        let mut config = AppConfig::default();
        config.dock.bars.push(DockBarConfig { id: "other".into(), ..Default::default() });
        let row = TABS[DOCK_TAB].rows.iter().find(|row| row.title == "智能点击穿透").unwrap();
        let Control::Toggle(binding) = &row.control else { panic!("missing toggle") };
        *(binding.write)(&mut config, 1) = false;
        assert!(*(binding.read)(&config, 0));
        assert!(!*(binding.read)(&config, 1));
        for name in ["锁定布局", "断屏时临时移至主屏", "桌面图标避让"] {
            let row = TABS[DOCK_TAB].rows.iter().find(|row| row.title == name).unwrap();
            let Control::Toggle(binding) = &row.control else { panic!("missing toggle") };
            *(binding.write)(&mut config, 1) = true;
            assert!(*(binding.read)(&config, 1));
            assert!(!*(binding.read)(&config, 0));
        }
    }

    #[test]
    fn edge_hint_style_applies_only_to_the_selected_dock() {
        let mut config = AppConfig::default();
        config.dock.bars.push(DockBarConfig {
            id: "side".into(),
            edge: DockEdge::Left,
            edge_hint: true,
            ..Default::default()
        });
        let row = TABS[DOCK_TAB].rows.iter().find(|row| row.title == "边缘提示样式").unwrap();
        let Control::Choices(choices) = &row.control else {
            panic!("missing edge hint styles");
        };
        assert_eq!(
            choices.labels,
            [
                "液态棱镜胶囊",
                "极光微光带",
                "呼吸光点阵",
                "月牙磁吸耳翼",
                "棱镜流光针",
                "自适应反色细轨",
            ]
        );
        assert!((choices.enabled)(&config, 1, 2));
        (choices.write)(&mut config, 1, 2);
        assert_eq!(bar(&config, 1).edge_hint_style, DockEdgeHintStyle::Dots);
        assert_eq!(bar(&config, 1).edge_hint_length, 68.0);
        assert_eq!(bar(&config, 0).edge_hint_style, DockEdgeHintStyle::Capsule);
        set_dock_edge(&mut config, 1, DockEdge::Floating);
        assert!(!(choices.enabled)(&config, 1, 2));
        for mode in [DockHideMode::AutoHide, DockHideMode::AlwaysHide] {
            set_dock_hide_mode(&mut config, 1, mode);
            assert!((choices.enabled)(&config, 1, 2));
        }

        let color_row = TABS[DOCK_TAB].rows.iter().find(|row| row.title == "边缘提示主题色").unwrap();
        let Control::Choices(colors) = &color_row.control else {
            panic!("missing edge hint colors");
        };
        assert_eq!(colors.labels, ["自动冷白", "极光青蓝", "琥珀暖金", "虹彩紫粉"]);
        (colors.write)(&mut config, 1, 3);
        assert_eq!(bar(&config, 1).edge_hint_color, DockEdgeHintColor::Prism);
        assert_eq!(bar(&config, 0).edge_hint_color, DockEdgeHintColor::White);
    }

    #[test]
    fn dock_material_choice_applies_the_preset_to_the_selected_bar() {
        let mut config = AppConfig::default();
        let mut bar = DockBarConfig {
            id: "dock-2".into(),
            ..Default::default()
        };
        bar.containers[0].columns = Some(6);
        config.dock.bars.push(bar);
        let Control::Choices(material) = &TABS[DOCK_TAB].rows[1].control else {
            panic!("missing material choice");
        };

        (material.write)(&mut config, 1, 1);
        let style = container(&config, 1);
        assert_eq!(style.material, DockMaterial::LiquidGlass);
        assert_eq!(
            (
                style.opacity,
                style.glass,
                style.corner_radius,
                style.border
            ),
            (0.0, 0.7, 22.0, 1.0)
        );
        assert_eq!(style.columns, Some(6));
        assert_eq!(container(&config, 0).material, DockMaterial::ModularPills);

        (material.write)(&mut config, 1, 0);
        let style = container(&config, 1);
        assert_eq!(style.material, DockMaterial::Transparent);
        assert_eq!((style.opacity, style.glass, style.border), (0.0, 0.0, 0.0));
        assert_eq!(style.columns, Some(6));
    }

    #[test]
    fn dock_material_choices_preserve_grid_and_transparency() {
        let mut config = AppConfig::default();
        let Control::Choices(material) = &TABS[DOCK_TAB].rows[1].control else {
            panic!("missing material choice")
        };
        container_mut(&mut config, 0).rows = 3;
        for (index, expected) in [
            DockMaterial::Transparent,
            DockMaterial::LiquidGlass,
            DockMaterial::Mica,
            DockMaterial::Metal,
            DockMaterial::Paper,
            DockMaterial::Borderless,
        ]
        .into_iter()
        .enumerate()
        {
            (material.write)(&mut config, 0, index);
            let style = container(&config, 0);
            assert_eq!(style.material, expected);
            assert_eq!(style.rows, 3);
            assert_eq!(expected.surface(), expected);
        }
    }

    #[test]
    fn visualizer_choices_write_borderless_styles_and_palettes() {
        let mut config = AppConfig::default();
        let tab = TABS.iter().find(|tab| tab.title == "桌面音乐频谱").unwrap();
        let choices = |title| {
            let row = tab.rows.iter().find(|row| row.title == title).unwrap();
            let Control::Choices(choices) = &row.control else {
                panic!("missing choices");
            };
            choices
        };
        (choices("频谱音源").write)(&mut config, 0, 1);
        (choices("律动响应").write)(&mut config, 0, 2);
        assert_eq!(config.visualizer.source, "cloudmusic.exe");
        (choices("频谱音源").write)(&mut config, 0, 3);
        assert_eq!(config.visualizer.source, "cloudmusic.exe,spotify.exe");
        (choices("频谱音源").write)(&mut config, 0, 1);
        assert_eq!(config.visualizer.source, "spotify.exe");
        (choices("频谱音源").write)(&mut config, 0, 0);
        assert_eq!(config.visualizer.source, "system");
        for (label, value) in [("阻尼柔和度",22),("视觉存在感",135)] {
            let Control::Slider(slider) = &tab.rows.iter().find(|r| r.title == label).unwrap().control else { panic!() };
            slider.write(&mut config,0,value);
            assert_eq!(slider.read(&config,0),value);
        }
        assert_eq!(config.visualizer.damping_decay,0.22);
        assert_eq!(config.visualizer.presence_scale,1.35);
        (choices("物理阻尼与存在感").write)(&mut config, 0, 0);
        assert_eq!(config.visualizer.damping_decay,0.11);
        assert_eq!(config.visualizer.presence_scale,1.0);
        assert_eq!(config.visualizer.response, "beat");
        for (index, expected) in lumi_core::config::Visualizer::SPECTRUM_STYLES
            .into_iter().enumerate()
        {
            config.visualizer.anchor = "screen_bottom".into();
            config.visualizer.position = Some([10.0, 20.0]);
            config.visualizer.size = Some([640.0, 240.0]);
            (choices("波形样式").write)(&mut config, 0, index);
            assert_eq!(config.visualizer.style, expected);
            assert_eq!(config.visualizer.anchor, "screen_bottom");
            assert_eq!(config.visualizer.position, Some([10.0, 20.0]));
            assert_eq!(config.visualizer.size, Some([640.0, 240.0]));
        }
        for (index, expected) in ["original", "prism", "auto", "ice_aurora", "warm_twilight", "mint_breeze", "violet_mist"]
            .into_iter().enumerate()
        {
            (choices("频谱配色").write)(&mut config, 0, index);
            assert_eq!(config.visualizer.palette, expected);
        }
        (choices("对齐位置").write)(&mut config, 0, 2);
        assert_eq!(config.visualizer.anchor, "screen_bottom");
        let size_modes = choices("铺展宽度");
        for (index, expected) in ["standard", "half_width", "full_width"].into_iter().enumerate() {
            (size_modes.write)(&mut config, 0, index);
            assert_eq!((size_modes.selected)(&config, 0), Some(index));
            let saved = format!("[visualizer]\nsize_mode = '{expected}'");
            assert_eq!(AppConfig::parse(&saved).unwrap().visualizer.size_mode, config.visualizer.size_mode);
        }
        assert_eq!(AppConfig::parse("[visualizer]\nsize_mode = 'half_screen'").unwrap().visualizer.size_mode,
            lumi_core::config::SpectrumSizeMode::HalfWidth);
        assert_eq!(AppConfig::parse("[visualizer]\nsize_mode = 'full_screen'").unwrap().visualizer.size_mode,
            lumi_core::config::SpectrumSizeMode::FullWidth);
    }

    #[test]
    fn companion_reset_preserves_unlisted_fields_and_other_tabs() {
        let mut config = AppConfig::default();
        config.island.show_overview_tab = false;
        config.weather.enabled = false;
        config.clipboard.enabled = false;
        config.visualizer.style = "twin_ribbons".into();
        config.visualizer.edge_feather_ratio = 0.4;
        assert!(!config.weather.enabled);
        assert_eq!(config.visualizer.edge_feather_ratio, 0.4);
        reset_tab(COMPANION_TAB, &mut config, 0);
        assert!(config.island.show_overview_tab);
        assert!(config.weather.enabled);
        assert!(!config.clipboard.enabled);
        assert_eq!(config.visualizer.style, "twin_ribbons");
    }

    #[test]
    fn audio_device_visibility_removes_case_insensitive_names_and_ids() {
        let mut config = AppConfig::default();
        config.audio.hidden_devices = vec!["DEVICE-ID".into(), "hÉADSET".into(), "Other".into()];
        let device = AudioDeviceEntry {
            id: "device-id".into(),
            name: "Héadset".into(),
            is_default: true,
        };
        assert!(device.is_hidden(&config));

        device.set_hidden(&mut config, false);
        assert!(!device.is_hidden(&config));
        assert_eq!(config.audio.hidden_devices, ["Other"]);
        device.set_hidden(&mut config, true);
        device.set_hidden(&mut config, true);
        assert!(device.is_hidden(&config));
        assert_eq!(config.audio.hidden_devices, ["Other", "Héadset"]);
    }

    #[test]
    fn phase_two_tab_resets_preserve_other_tabs_and_unlisted_fields() {
        let defaults = AppConfig::default();
        let mut config = defaults.clone();
        config.dock.bars.push(DockBarConfig {
            id: "secondary".into(),
            ..Default::default()
        });
        config.dock.bars[0].monitor = "secondary".into();
        config.dock.bars[0].containers[0].glass = 0.85;
        config.dock.bars[0].containers[0].border = 3.0;
        config.dock.bars[0].containers[0].ink_rgb = Some([25, 50, 75]);
        config.dock.bars[0].containers[0].tint_rgb = Some([25, 50, 75]);
        set_dock_edge(&mut config, 0, DockEdge::Floating);
        config.audio.hotkey_cycle_output = "Ctrl+A".into();
        config.audio.hidden_devices = vec!["Headset".into()];
        config.plugins.wnp_port = 9000;

        reset_tab(4, &mut config, 0);
        assert_eq!(bar(&config, 0).edge, defaults.dock.bars[0].edge);
        assert_eq!(bar(&config, 0).monitor, "secondary");
        assert_eq!(
            container(&config, 0).glass,
            defaults.dock.bars[0].containers[0].glass
        );
        assert_eq!(container(&config, 0).border, defaults.dock.bars[0].containers[0].border);
        assert_eq!(container(&config, 0).ink_rgb, Some([25, 50, 75]));
        assert_eq!(container(&config, 0).tint_rgb, None);
        assert_eq!(config.dock.bars[1].id, "secondary");
        assert_eq!(config.audio.hotkey_cycle_output, "Ctrl+A");
        assert_eq!(config.plugins.wnp_port, 9000);

        reset_tab(AUDIO_TAB, &mut config, 0);
        assert_eq!(config.audio, defaults.audio);
        assert_eq!(config.plugins.wnp_port, 9000);
        assert_eq!(bar(&config, 0).monitor, "secondary");

        config.audio.hotkey_cycle_input = "Ctrl+B".into();
        reset_tab(PROGRAM_TAB, &mut config, 0);
        assert_eq!(config.plugins.wnp_port, defaults.plugins.wnp_port);
        assert_eq!(config.audio.hotkey_cycle_input, "Ctrl+B");
        assert_eq!(bar(&config, 0).monitor, "secondary");
    }

    #[test]
    fn tab_reset_preserves_other_tabs_and_unlisted_matching_section_fields() {
        let mut config = AppConfig::default();
        config.island.expand_duration_ms = 380;
        config.island.leave_grace_ms = 400;
        config.island.edge = "left".into();
        config.island.monitor = "secondary".into();
        config.visualizer.bar_count = 16;
        TABS[0].reset(&mut config, 0);
        assert_eq!(config.island.expand_duration_ms, 260);
        assert_eq!(config.island.leave_grace_ms, 260);
        assert_eq!(config.island.edge, "left");
        assert_eq!(config.island.monitor, "secondary");
        assert_eq!(config.visualizer.bar_count, 16);
    }
}
