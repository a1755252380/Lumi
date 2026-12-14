use std::sync::LazyLock;

use lumi_core::config::{
    AppConfig, Dock, DockAutoHideSpeed, DockBarConfig, DockContainerConfig, DockEdge,
    DockEdgeHintColor, DockEdgeHintStyle, DockHideMode, DockMaterial, Island, IslandExpandedSize,
    IslandPanelSlot, MAX_SPECTRUM_BARS,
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
    style.opacity = 0.0;
    if matches!(material, DockMaterial::FrostedIsland | DockMaterial::PrismGlass | DockMaterial::AmbientAura) {
        style.reflection = false;
    }
    match material {
        DockMaterial::Transparent => {
            style.glass = 0.0;
            style.border = 0.0;
        }
        DockMaterial::AppleGlass
        | DockMaterial::ModularPills
        | DockMaterial::FrostedIsland
        | DockMaterial::PrismGlass
        | DockMaterial::MultiGrid => {
            style.glass = 0.7;
            style.corner_radius = 22.0;
            style.border = 1.0;
            if material == DockMaterial::MultiGrid && style.rows == 1 {
                style.rows = 2;
                style.columns.get_or_insert(style.slot_count.unwrap_or(6));
            }
        }
        DockMaterial::AmbientAura => {
            style.glass = 0.0;
            style.border = 0.0;
        }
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
    OpenDataDirectory,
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
    ($section:ident.$field:ident) => {
        Binding {
            read: |config, _| &config.$section.$field,
            write: |config, _| &mut config.$section.$field,
        }
    };
}

macro_rules! toggle {
    ($title:literal, $desc:literal, $section:ident.$field:ident) => {
        Row {
            title: $title,
            description: $desc,
            control: Control::Toggle(binding!($section.$field)),
            presets: false,
        }
    };
}

macro_rules! slider {
    ($title:literal, $desc:literal, $section:ident.$field:ident, $min:literal, $max:expr, $step:literal, $unit:literal, $presets:literal) => {
        Row {
            title: $title,
            description: $desc,
            control: Control::Slider(Slider {
                binding: SliderBinding::Integer(binding!($section.$field)),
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
    ($title:literal, $desc:literal, $section:ident.$field:ident, &[$(($label:literal, $value:expr)),+ $(,)?]) => {
        choice_row!(
            $title, $desc,
            |config, _| config.$section.$field.as_str(),
            |config: &mut AppConfig, _, value| config.$section.$field = value,
            |_, _, _| true,
            [$(($label, $value)),+]
        )
    };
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
        for row in self.rows {
            match &row.control {
                Control::Toggle(binding) => binding.reset(config, dock, &defaults),
                Control::Slider(slider) => slider.reset(config, dock, &defaults),
                Control::Choices(choices) => {
                    if let Some(index) = (choices.selected)(&defaults, 0) {
                        (choices.write)(config, dock, index);
                    }
                }
                Control::StandbyIcon(slot) => {
                    config.island.standby_icons[*slot] = defaults.island.standby_icons[*slot].clone();
                }
                Control::Hotkey(binding) | Control::TaskbarText(binding) => binding.reset(config, dock, &defaults),
                Control::OpenDiagnostics
                | Control::OpenDataDirectory
                | Control::ResetAll
                | Control::ExpressionPreviews(_)
                | Control::Section
                | Control::Info => {}
            }
        }
    }
}

pub(super) fn reset_tab(tab: usize, config: &mut AppConfig, dock: usize) {
    TABS[tab].reset(config, dock);
    if tab == ISLAND_LOOK_TAB {
        config.island.expanded_slots = IslandPanelSlot::DEFAULT_ORDER.to_vec();
    }
    if tab == AUDIO_TAB {
        config.audio.hidden_devices = AppConfig::default().audio.hidden_devices;
    }
}

/// 按任务栏子分区独立恢复默认设置（0=外观 1=布局 2=智能隐藏 3=鼠标手势 4=动画）。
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
            t.layout = d.layout;
            t.floating = d.floating;
            t.radius = d.radius;
            t.individual_corners = d.individual_corners;
            t.radius_tl = d.radius_tl;
            t.radius_tr = d.radius_tr;
            t.radius_bl = d.radius_bl;
            t.radius_br = d.radius_br;
            t.separate_sides = d.separate_sides;
            t.side_margin = d.side_margin;
            t.right_margin = d.right_margin;
            t.top_margin = d.top_margin;
            t.bottom_margin = d.bottom_margin;
            t.full_on_maximize = d.full_on_maximize;
            t.border_width = d.border_width;
            t.border_hex = d.border_hex;
            t.border_opacity = d.border_opacity;
            t.shadow_enabled = d.shadow_enabled;
            t.segment_materials = d.segment_materials;
            t.segment_left_mode = d.segment_left_mode;
            t.segment_center_mode = d.segment_center_mode;
            t.segment_right_mode = d.segment_right_mode;
            t.experimental_metrics = d.experimental_metrics;
            t.taskbar_size = d.taskbar_size;
            t.icon_spacing = d.icon_spacing;
            t.hide_widgets = d.hide_widgets;
            t.hide_search = d.hide_search;
            t.hide_task_view = d.hide_task_view;
        }
        2 => {
            t.hide_mode = d.hide_mode;
            t.hide_apps = d.hide_apps;
            t.release_workarea = d.release_workarea;
            t.show_delay = d.show_delay;
            t.hide_delay = d.hide_delay;
            t.wake_edge = d.wake_edge;
        }
        3 => {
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
        4 => {
            t.motion = d.motion;
            t.show_duration_ms = d.show_duration_ms;
            t.hide_duration_ms = d.hide_duration_ms;
        }
        5 => {
            t.info_widget_enabled = d.info_widget_enabled;
            t.info_widget_mode = d.info_widget_mode;
            t.info_widget_side = d.info_widget_side;
            t.info_widget_refresh_ms = d.info_widget_refresh_ms;
        }
        _ => {}
    }
}

pub(super) const MAIL_TAB: usize = 8;
pub(super) const QUOTA_TAB: usize = 9;
#[cfg(test)]
const PROGRAM_TAB: usize = 10;
pub(super) const EXTENSIONS_TAB: usize = 11;
pub(super) const PLUGIN_SETTINGS_TAB: usize = 12;

pub(super) const TABS: [Tab; 13] = [
    Tab {
        nav: "灵动岛交互",
        title: "灵动岛 · 交互与动效",
        description: "调节灵动岛的展开速度、触发灵敏度以及遇到全屏应用时的处理方式。",
        rows: &[
            slider!(
                "展开与收起速度",
                "调节灵动岛弹出和缩回的动画快慢。",
                island.expand_duration_ms,
                100,
                600,
                10,
                " ms",
                true
            ),
            slider!(
                "鼠标悬停等待",
                "鼠标停在灵动岛上多久后再展开，防止划过误触。",
                island.hover_dwell_ms,
                0,
                800,
                10,
                " ms",
                false
            ),
            slider!(
                "移开后收起延迟",
                "鼠标离开灵动岛后，等待多久再自动收起。",
                island.leave_grace_ms,
                50,
                1000,
                10,
                " ms",
                false
            ),
            slider!(
                "轻量提示停留时间",
                "音量调节、切歌等小提示自动消失前的显示时长。",
                island.toast_duration_ms,
                1000,
                6000,
                100,
                " ms",
                false
            ),
            choices!(
                "应用在前台时",
                "点击展开保留状态条，沉到桌面会放到应用窗口后方，隐藏后可悬停原停靠位置唤回。",
                island.app_open_policy,
                &[
                    ("点击展开", "click_only"),
                    ("沉到桌面", "demote"),
                    ("隐藏", "hide")
                ]
            ),
            toggle!("自动避让", "无全屏应用时，灵动岛会在所有模式下沿停靠边避开窗口。", island.auto_avoidance),
            toggle!("启用挤压态", "仅在点击展开模式下生效。窗口挡住灵动岛且没有侧移空间时，显示可点击的挤压状态。", island.squeeze_enabled),
            choices!("挤压表情", "自动模式会根据最大化或窗口重叠选择表情。", island.squeeze_style,
                &[("自动", "auto"), ("探头偷看", "peek"), ("压扁挣扎", "struggle"),
                    ("努力顶出", "push"), ("委屈被挤", "pout")]),
            slider!("挤压厚度", "", island.squeeze_thickness, 6, 14, 1, " DIP", false),
            choices!("出场动画", "灵动岛出现或解除挤压时播放。", island.entrance_animation,
                &[("机器人拉出", "robot_pull"), ("探头滑出", "peek_slide"),
                    ("液态滴落", "liquid_drop"), ("弹性蹦出", "spring_pop"),
                    ("扫描开机", "cyber_scan"), ("光缝传送", "portal_warp"),
                    ("自动随机", "random"), ("关闭", "off")]),
            toggle!(
                "展开时自动切到音乐页",
                "开始或恢复播放时切换，关闭后保留当前页面。",
                island.switch_to_music_when_expanded
            ),
            toggle!(
                "搭子工资联动",
                "收入达标或下班时，小搭子会做出回应。",
                island.salary_reactions
            ),
            slider!("搭子设备数量", "首页最多显示的在线设备数。", island.companion_device_limit, 1, 4, 1, " 台", false),
            toggle!("合并显示多模型额度", "同一账户的三至四个周期额度在一页显示。", island.compare_quota_windows),
            toggle!("搭子显示置物架", "没有通知时显示暂存文件数量，点击进入置物页。", island.companion_shelf),
            toggle!("底部图标导航", "天气和邮箱独立显示，扩展收纳到更多。高度不足 280 时使用顶部页签。", island.island_icon_nav),
            toggle!("悬停快捷控歌", "悬停显示上一首、播放和下一首。点击歌名展开完整面板。", island.quick_music_controls),
        ],
    },
    Tab {
        nav: "灵动岛外观",
        title: "灵动岛 · 外观与显示",
        description: "设置灵动岛的停靠位置、造型和展示的信息内容。",
        rows: &[
            toggle!("开启灵动岛", "在屏幕边缘显示灵动岛状态栏。", island.enabled),
            choice_row!(
                "待机显示", "空闲时常驻，或移到屏幕边缘呼出。",
                |config, _| config.island.show_idle,
                |config: &mut AppConfig, _, value| config.island.show_idle = value,
                |_, _, _| true,
                [("常驻显示", true), ("悬停呼出", false)]
            ),
            choices!(
                "灵动岛配色", "可随壁纸顶部亮度调整，也可固定配色。",
                island.theme_mode,
                &[("跟随壁纸", "auto"), ("深色", "dark"), ("浅色", "light")]
            ),
            choices!(
                "停靠位置",
                "选择灵动岛吸附在屏幕的哪一条边。",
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
                "贴合顶部时可使用刘海样式，其余位置为悬浮胶囊。",
                island.style,
                &[("顶部刘海", "notch"), ("悬浮胶囊", "pill")]
            ),
            choice_row!(
                "展开尺寸",
                "调整宽度或高度会切换到自定义。",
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
                "播放音乐时在灵动岛上滚动显示歌词。",
                island.show_lyrics
            ),
            toggle!(
                "显示系统状态提示",
                "调节音量或切换设备时弹出轻量提示。",
                island.show_system_indicators
            ),
            toggle!("显示额度监控页", "在灵动岛展开面板中显示「额度」独立标签页。", island.show_quota_tab),
            toggle!("显示无线外设", "在灵动岛「设备音频」中显示无线外设和电量。", island.show_device_tab),
            section("表情"),
            toggle!("状态表情", "机器人随音乐、交互和系统事件切换表情。", island.robot_expressions),
            toggle!("桌面陪伴", "根据闲置、持续输入和系统报告的视频播放改变表情。输入判断仅使用本机活动时间和鼠标位置。", island.robot_companionship),
            choices!(
                "陪伴性格",
                "控制表情联动和趣味彩蛋频率，戏精搭子开启全套互动与场景反馈。",
                island.robot_companion_style,
                &[("安静", "quiet"), ("克制陪伴", "balanced"), ("戏精搭子", "playful")]
            ),
            toggle!("表情动效", "开启眨眼、视线跟随和节拍动作。", island.robot_face_motion),
            toggle!("手势联动", "根据表情自动挥手、鼓掌、比心或做出其他手势。", island.robot_gestures),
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
            toggle!("自动显示外设电量", "为选中「自动外设」的位置显示电量。", island.show_standby_devices),
            Row { title: "左侧图标", description: "", control: Control::StandbyIcon(0), presets: false },
            Row { title: "右侧图标", description: "", control: Control::StandbyIcon(1), presets: false },
        ],
    },
    Tab {
        nav: "桌面频谱",
        title: "桌面音乐频谱",
        description: "随电脑播放的声音实时跳动，支持移动、缩放和自定义配色。",
        rows: &[
            toggle!(
                "开启桌面频谱",
                "播放音乐或视频时在桌面显示律动频谱。",
                visualizer.enabled
            ),
            choice_row!("频谱音源", "应用可多选，系统输出单独使用。",
                |config, _| config.visualizer.source.as_str(),
                |config: &mut AppConfig, _, name: String| config.visualizer.toggle_source(&name),
                |_, _, _| true, [
                ("系统输出", "system"), ("网易云音乐", "cloudmusic.exe"), ("QQ 音乐", "qqmusic.exe"),
                ("Spotify", "spotify.exe"), ("酷狗", "kugou.exe"), ("酷我", "kwmusic.exe"), ("波点音乐", "bodian_pc.exe"),
                ("Chrome", "chrome.exe"), ("Edge", "msedge.exe"), ("Firefox", "firefox.exe")
            ]),
            choices!("律动响应", "轻柔适合背景音乐，节奏突出鼓点。", visualizer.response, &[
                ("轻柔", "soft"), ("均衡", "balanced"), ("节奏", "beat")
            ]),
            toggle!("实时预览", "关闭后使用样式演示。", visualizer.live_preview),
            choice_row!(
                "波形样式",
                "切换时保留位置与尺寸。",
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
                "无声时轻微律动，关闭后保持静止。",
                visualizer.idle_breathing
            ),
            slider!(
                "频谱柱数量",
                "数量越多波形越细腻，数量越少律动越饱满。",
                visualizer.bar_count,
                8,
                MAX_SPECTRUM_BARS,
                2,
                " 根",
                false
            ),
            percent_slider!("阻尼柔和度", "数值越小，波形回落越慢。", damping_decay, 5, 22, 1, 100.0, "decimal"),
            percent_slider!("视觉存在感", "调整波形高度与亮度。", presence_scale, 45, 135, 5, 100.0, "%"),
            choice_row!(
                "物理阻尼与存在感",
                "仅重置上方两项。",
                |config, _| config.visualizer.damping_decay != 0.11 || config.visualizer.presence_scale != 1.0,
                |config: &mut AppConfig, _, _: bool| {
                    let defaults = lumi_core::config::Visualizer::default();
                    config.visualizer.damping_decay = defaults.damping_decay;
                    config.visualizer.presence_scale = defaults.presence_scale;
                },
                |_, _, _| true,
                [("重置", false)]
            ),
            percent_slider!("响应灵敏度", "调整频谱对音量变化的响应强度。", sensitivity, 50, 250, 5, 100.0, "%"),
            percent_slider!("边缘羽化", "向频谱两端渐隐，让波形融入桌面。", edge_feather_ratio, 0, 40, 1, 100.0, "%"),
            percent_slider!("频谱不透明度", "调整无边框效果的整体亮度。", opacity, 20, 100, 1, 100.0, "%"),
            section("位置"),
            choices!("频谱屏幕", "副屏断开后暂用主屏。", visualizer.display, &[
                ("跟随灵动岛", "island"), ("主屏", "primary"), ("首个副屏", "secondary")
            ]),
            toggle!("全屏暂停", "频谱所在屏幕全屏时暂停桌面绘制。", visualizer.pause_fullscreen),
            toggle!("电池省电", "使用电池时降低频谱帧率并暂停静音呼吸。", visualizer.battery_saver),
            choice_row!(
                "显示位置",
                "桌面频谱位于普通窗口后方。",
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
                "自由悬浮可以移动和缩放，自动对齐会将频谱居中贴在所选边缘。",
                visualizer.anchor,
                &[("自由悬浮", "floating"), ("任务栏上方", "above_taskbar"), ("屏幕底部", "screen_bottom")]
            ),
            choice_row!(
                "铺展宽度",
                "半宽和全宽以屏幕宽度为准，高度和垂直位置保持不变。",
                |config, _| config.visualizer.size_mode,
                |config: &mut AppConfig, _, mode| config.visualizer.size_mode = mode,
                |config, _, _| config.visualizer.mount != "embedded_only",
                [
                    ("标准", lumi_core::config::SpectrumSizeMode::Standard),
                    ("半宽", lumi_core::config::SpectrumSizeMode::HalfWidth),
                    ("全宽", lumi_core::config::SpectrumSizeMode::FullWidth),
                ]
            ),
            percent_slider!("默认高度", "恢复默认布局时使用的高度。", height_px, 80, 360, 10, 1.0, " px"),
            toggle!(
                "解锁位置与大小",
                "在自由悬浮时，拖动框内移动频谱，拖动边缘或四角缩放。",
                visualizer.drag_unlocked
            ),
            choice_row!(
                "恢复默认布局",
                "恢复当前样式的默认位置和大小。",
                |config, _| config.visualizer.position.is_some() || config.visualizer.size.is_some()
                    || config.visualizer.size_mode != lumi_core::config::SpectrumSizeMode::Standard,
                |config: &mut AppConfig, _, _: bool| {
                    config.visualizer.position = None;
                    config.visualizer.size = None;
                    config.visualizer.size_mode = Default::default();
                },
                |_, _, _| true,
                [("恢复默认", false)]
            ),
            section("颜色"),
            choice_row!(
                "频谱配色",
                "选择配色会清除已应用的自定义颜色。",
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
            toggle!("跟随歌曲封面配色", "自动配色时使用当前歌曲封面的主色。", visualizer.sync_album_color),
        ],
    },
    Tab {
        nav: "任务栏",
        title: "任务栏",
        description: "关闭美化即可恢复系统任务栏，并保留当前方案。",
        rows: &[
            toggle!(
                "任务栏美化（关闭恢复原生）",
                "自动将系统任务栏设为透明、毛玻璃或亚克力效果。",
                taskbar.enabled
            ),
            toggle!(
                "Win11 原生透明引擎",
                "推荐开启；如遇兼容问题可关闭切换为传统模式。",
                taskbar.use_win11_tap
            ),
            choices!(
                "在桌面时的任务栏",
                "没有最大化窗口时，任务栏呈现的外观效果。",
                taskbar.desktop_mode,
                TASKBAR_MODES
            ),
            choices!(
                "窗口最大化时的任务栏",
                "有应用全屏或最大化时，任务栏呈现的外观效果。",
                taskbar.maximized_mode,
                TASKBAR_MODES
            ),
            toggle!("智能场景", "关闭后固定使用桌面材质。", taskbar.smart_scenes),
            choices!("普通窗口", "", taskbar.window_mode, &[
                ("跟随桌面", "inherit"), ("全透明", "clear"), ("毛玻璃", "blur"),
                ("亚克力", "acrylic"), ("系统默认", "normal")
            ]),
            choices!("开始菜单与搜索", "", taskbar.search_mode, TASKBAR_MODES),
            choices!("全屏", "", taskbar.fullscreen_mode, &[
                ("跟随游戏模式", "inherit"), ("全透明", "clear"), ("毛玻璃", "blur"),
                ("亚克力", "acrylic"), ("系统默认", "normal")
            ]),
            Row {
                title: "应用与屏幕规则",
                description: "code.exe=blur；DISPLAY2=clear",
                control: Control::TaskbarText(binding!(taskbar.rules)),
                presets: false,
            },
            toggle!("自定义着色（透明与亚克力）", "", taskbar.custom_tint),
            Row {
                title: "背景色",
                description: "#RRGGBB",
                control: Control::TaskbarText(binding!(taskbar.tint_hex)),
                presets: false,
            },
            slider!("着色不透明度", "", taskbar.tint_opacity, 0, 100, 1, "%", false),
            choice_row!("布局", "", |config, _| {
                let t = &config.taskbar;
                if !t.enabled
                    && t.layout == "keep"
                    && t.hide_mode == "system"
                    && !t.gestures_enabled()
                    && !t.hot_corners_enabled()
                    && !t.chrome_or_shell_enabled()
                {
                    "native"
                } else { t.layout.as_str() }
            }, |config: &mut AppConfig, _, value: String| {
                let t = &mut config.taskbar;
                if value == "native" {
                    t.enabled = false;
                    t.layout = "keep".into();
                    t.floating = false;
                    t.hide_mode = "system".into();
                    t.release_workarea = false;
                    t.middle_open = false;
                    t.double_desktop = false;
                    t.clock_double_click = false;
                    t.wheel_volume = false;
                    t.wheel_brightness = false;
                    t.wheel_desktop = false;
                    t.corner_bl_action = "none".into();
                    t.corner_br_action = "none".into();
                    t.border_width = 0;
                    t.shadow_enabled = false;
                    t.segment_materials = false;
                    t.experimental_metrics = false;
                    t.taskbar_size = "system".into();
                    t.icon_spacing = 0;
                    t.hide_widgets = false;
                    t.hide_search = false;
                    t.hide_task_view = false;
                    t.hover_mode = "inherit".into();
                    t.info_widget_enabled = false;
                } else { t.layout = value; }
            }, |_, _, _| true, [
                ("保持系统布局", "keep"), ("整体", "whole"), ("三段", "three"),
                ("双段", "two"), ("动态", "dynamic"), ("原生（关闭全部增强）", "native")
            ]),
            toggle!("悬浮", "", taskbar.floating),
            slider!("圆角", "", taskbar.radius, 0, 32, 1, " DIP", false),
            slider!("左右边距", "", taskbar.side_margin, 0, 100, 1, " DIP", false),
            slider!("顶部边距", "", taskbar.top_margin, 0, 24, 1, " DIP", false),
            slider!("底部边距", "", taskbar.bottom_margin, 0, 48, 1, " DIP", false),
            toggle!("最大化时恢复完整布局", "", taskbar.full_on_maximize),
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
            choices!("过渡动画风格", "", taskbar.motion, &[
                ("无", "off"), ("轻柔", "gentle"), ("流畅", "smooth"), ("弹性", "spring")
            ]),
            toggle!("空白区 Ctrl + 滚轮切换虚拟桌面", "", taskbar.wheel_desktop),
            toggle!("空白区 Shift + 滚轮调节亮度（DDC/CI）", "", taskbar.wheel_brightness),
            toggle!("分别设置四角", "", taskbar.individual_corners),
            slider!("左上", "", taskbar.radius_tl, 0, 32, 1, " DIP", false),
            slider!("右上", "", taskbar.radius_tr, 0, 32, 1, " DIP", false),
            slider!("左下", "", taskbar.radius_bl, 0, 32, 1, " DIP", false),
            slider!("右下", "", taskbar.radius_br, 0, 32, 1, " DIP", false),
            toggle!("分别设置左右边距", "", taskbar.separate_sides),
            slider!("右边距", "", taskbar.right_margin, 0, 100, 1, " DIP", false),
            Row {
                title: "按应用隐藏列表",
                description: "填写 .exe 文件名，分号分隔，如 code.exe；chrome.exe",
                control: Control::TaskbarText(binding!(taskbar.hide_apps)),
                presets: false,
            },
            toggle!(
                "隐藏后释放工作区空间",
                "隐藏完成后将底部空间释放给最大化窗口，唤醒或退出时自动还原。",
                taskbar.release_workarea
            ),
            slider!("显示动画时长", "", taskbar.show_duration_ms, 0, 1000, 20, " ms", false),
            slider!("隐藏动画时长", "", taskbar.hide_duration_ms, 0, 1000, 20, " ms", false),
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
            toggle!("双击时钟打开日历", "双击系统时钟区域弹出日历与通知中心。", taskbar.clock_double_click),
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
            toggle!("壁纸自动取色", "根据当前桌面壁纸底部主色自动调整任务栏着色。", taskbar.wallpaper_tint),
            Row {
                title: "渐变结束色",
                description: "#RRGGBB（选择“渐变”材质时生效）",
                control: Control::TaskbarText(binding!(taskbar.gradient_end_hex)),
                presets: false,
            },
            toggle!("深色 / 浅色模式独立配置", "开启后可为浅色主题单独指定桌面与最大化材质。", taskbar.separate_theme_modes),
            choices!("浅色模式 · 桌面材质", "", taskbar.light_desktop_mode, TASKBAR_MODES_OR_INHERIT),
            choices!("浅色模式 · 最大化材质", "", taskbar.light_maximized_mode, TASKBAR_MODES_OR_INHERIT),
            choices!("鼠标悬停材质", "鼠标停留在任务栏上时临时切换材质以提升可读性。", taskbar.hover_mode, TASKBAR_MODES_OR_INHERIT),
            toggle!("节能模式自动降级", "Windows 节电模式开启时自动降级高开销模糊特效。", taskbar.battery_saver_downgrade),
            toggle!("远程桌面自动降级", "远程桌面会话下自动降级为轻量外观。", taskbar.rdp_downgrade),
            slider!("边框宽度", "为任务栏轮廓添加细边框（0 为关闭）。", taskbar.border_width, 0, 3, 1, " px", false),
            Row {
                title: "边框颜色",
                description: "#RRGGBB",
                control: Control::TaskbarText(binding!(taskbar.border_hex)),
                presets: false,
            },
            slider!("边框不透明度", "", taskbar.border_opacity, 0, 100, 1, "%", false),
            toggle!("悬浮阴影", "在悬浮或圆角轮廓下方渲染柔和阴影。", taskbar.shadow_enabled),
            toggle!("分段独立材质", "三段或双段布局下为各段分别指定外观表面。", taskbar.segment_materials),
            choices!("左段材质", "", taskbar.segment_left_mode, TASKBAR_MODES_OR_INHERIT),
            choices!("中段材质", "", taskbar.segment_center_mode, TASKBAR_MODES_OR_INHERIT),
            choices!("右段材质", "", taskbar.segment_right_mode, TASKBAR_MODES_OR_INHERIT),
            toggle!("实验性尺寸与间距调整", "独立实验性开关，关闭或退出微光时自动还原系统原值。", taskbar.experimental_metrics),
            choices!("任务栏高度与图标尺寸", "修改 Windows TaskbarSi 偏好（部分系统版本需重启资源管理器生效）。", taskbar.taskbar_size, &[
                ("跟随系统", "system"), ("紧凑（小）", "small"), ("标准（中）", "medium"), ("宽松（大）", "large")
            ]),
            slider!("分段内边距扩展", "调整各分段轮廓的额外留白间距。", taskbar.icon_spacing, 0, 24, 1, " DIP", false),
            toggle!("隐藏天气 / 小组件按钮", "关闭或退出时自动恢复系统原设置。", taskbar.hide_widgets),
            toggle!("隐藏搜索按钮", "关闭或退出时自动恢复系统原设置。", taskbar.hide_search),
            toggle!("隐藏任务视图按钮", "关闭或退出时自动恢复系统原设置。", taskbar.hide_task_view),
            toggle!(
                "启用任务栏信息组件",
                "在任务栏空白区域显示实时网速或系统状态；空间不足时自动避让隐藏，不强制改造布局。",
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
        description: "把常用程序直接拖到 Dock 容器即可固定；拖动边缘可按图标大小自由调整行列。",
        rows: &[
            toggle!("开启 Dock 容器", "在桌面上显示快捷 Dock 容器。", dock.enabled),
            choice_row!(
                "容器材质",
                "让图标直接浮在桌面上，或用柔和的玻璃背景衬托。",
                |config, dock| container(config, dock).material,
                set_dock_material,
                |_, _, _| true,
                [
                    ("纯透明", DockMaterial::Transparent),
                    ("苹果玻璃", DockMaterial::AppleGlass),
                    ("模块化胶囊", DockMaterial::ModularPills),
                    ("雾面悬浮岛", DockMaterial::FrostedIsland),
                    ("液态棱镜胶囊", DockMaterial::PrismGlass),
                    ("无界极光", DockMaterial::AmbientAura),
                    ("多行矩阵", DockMaterial::MultiGrid),
                ]
            ),
            choice_row!(
                "停靠位置",
                "快速定位到屏幕对应边缘；贴边后仍可直接拖动或用下方滑块自由调整沿边缘位置。",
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
                "贴边停靠时自由调节位置（0% 靠左上，50% 居中，100% 靠右下）；也可直接拖动 Dock 沿边缘滑动。",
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
                "自动避让在前台窗口靠近时收起，自动隐藏在鼠标移开后收起。悬浮 Dock 距工作区边缘 12 个逻辑像素以内时从边缘唤出，否则从原位置唤出。",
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
                "调整鼠标移入后展开和移开后收起的速度。",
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
                description: "贴边 Dock 可以从边缘唤出。远离边缘的悬浮 Dock 在窗口退出最大化后恢复，自动隐藏模式下仍可从原位置唤出。",
                control: Control::Toggle(Binding {
                    read: |config, dock| &bar(config, dock).hide_on_maximized,
                    write: |config, dock| &mut bar_mut(config, dock).hide_on_maximized,
                }),
                presets: false,
            },
            Row {
                title: "锁定布局",
                description: "锁定后仍可启动和切换应用，禁止在桌面移动、缩放或编辑此栏。",
                control: Control::Toggle(Binding {
                    read: |config, dock| &bar(config, dock).locked,
                    write: |config, dock| &mut bar_mut(config, dock).locked,
                }),
                presets: false,
            },
            Row {
                title: "断屏时临时移至主屏",
                description: "绑定的显示器离线时临时显示在主屏，重连后恢复原屏幕。",
                control: Control::Toggle(Binding {
                    read: |config, dock| &bar(config, dock).fallback_primary,
                    write: |config, dock| &mut bar_mut(config, dock).fallback_primary,
                }),
                presets: false,
            },
            dock_slider!(
                "图标大小",
                "调整快捷图标的显示尺寸，拖拽栏大小时也会按此步距对齐。",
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
                description: "设为 0 表示按图标数量自动伸缩；也可直接拖动图标栏左右边缘调整。",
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
                description: "设为 2 行以上即可排成 3×3、4×4 等桌面快捷面板；也可拖动上下边缘调整。",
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
                "鼠标滑过图标时的放大倍数，100% 表示不放大。",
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
                "调整图标栏与屏幕边缘之间的留白间距。",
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
                "0% 为完全透明（仅显示干净图标），调高可显示半透明底板。",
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
                "调整玻璃材质的底色浓度。",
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
                "开启底板或毛玻璃时，调整四个角的圆润程度。",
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
                "调整相邻两个图标之间的空隙大小。",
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
                description: "单行模式下在每个图标正下方绘制柔和的镜面倒影。",
                control: Control::Toggle(Binding {
                    read: |config, dock| &container(config, dock).reflection,
                    write: |config, dock| &mut container_mut(config, dock).reflection,
                }),
                presets: false,
            },
            Row {
                title: "显示图标文件名",
                description: "在 Dock 图标下方显示应用或文件名称。",
                control: Control::Toggle(Binding {
                    read: |config, dock| &bar(config, dock).show_labels,
                    write: |config, dock| &mut bar_mut(config, dock).show_labels,
                }),
                presets: false,
            },
            choice_row!(
                "边缘提示样式",
                "切换不同风格的屏幕边缘提示条，并自动载入对应推荐参数。",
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
                "默认自动冷白会随浅色/深色主题自适应对比度，也可切换光效主题色。",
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
                "调整边缘提示条沿屏幕边缘的基准长度。",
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
                "调整边缘提示条的基准粗细。",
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
                "调整边缘提示条常态下与屏幕边缘的距离。",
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
                "调整鼠标未靠近时边缘提示条的常态不透明度。",
                bar,
                bar_mut,
                edge_hint_idle_opacity,
                5,
                80,
                5,
                "%",
                100.0
            ),
        ],
    },
    Tab {
        nav: "音频快捷键",
        title: "音频设备与快捷键",
        description: "设置一键切换耳机/音箱或麦克风的全局快捷键，并隐藏不需要的设备。",
        rows: &[
            Row {
                title: "切换播放设备快捷键",
                description: "点击输入框后按下想要的组合键（例如 Alt+1）。",
                control: Control::Hotkey(binding!(audio.hotkey_cycle_output)),
                presets: false,
            },
            Row {
                title: "切换麦克风快捷键",
                description: "点击输入框后按下想要的组合键（例如 Alt+2）。",
                control: Control::Hotkey(binding!(audio.hotkey_cycle_input)),
                presets: false,
            },
        ],
    },
    Tab {
        nav: "蓝牙与外设",
        title: "蓝牙与无线外设",
        description: "管理蓝牙与 2.4G 外设电量监控、手动扫描状态，并查看当前已适配的设备型号。",
        rows: &[
            section("监控配置"),
            toggle!(
                "无线外设电量监控",
                "监测蓝牙耳机、AirPods 与 2.4G 键鼠电量，并在低电时提醒。",
                devices.enabled
            ),
            slider!(
                "外设轮询间隔",
                "温和查询外设电量的周期，间隔越长越省电。",
                devices.poll_interval_secs,
                60,
                600,
                30,
                "秒",
                false
            ),
            slider!(
                "低电量告警阈值",
                "外设电量低于该百分比时弹出提醒。",
                devices.low_battery_threshold,
                5,
                50,
                5,
                "%",
                false
            ),
            toggle!("显示离线外设", "在设备列表中保留近期曾连接但当前离线的外设。", devices.show_offline_devices),
            toggle!("真无线耳机分项电量", "为 AirPods 等耳机分别显示左耳、右耳与充电盒电量。", devices.show_earbuds_detail),
        ],
    },
    Tab {
        nav: "伴侣与天气",
        title: "伴侣与天气",
        description: "管理灵动岛天气与扩展页面显示；光影随行已迁移至扩展中心。",
        rows: &[
            section("天气"),
            toggle!("显示天气与扩展页", "在灵动岛中显示独立的「天气」页与扩展内容。", island.show_overview_tab),
            toggle!("天气监控", "在「天气」页显示当前天气和逐时预报。", weather.enabled),
            slider!("天气刷新间隔", "自动刷新天气数据的周期。", weather.refresh_interval_mins, 10, 120, 10, "分钟", false),
        ],
    },
    Tab {
        nav: "待办与邮箱",
        title: "待办与邮箱",
        description: "管理剪贴板记录、邮箱验证码监控和灵动岛「邮箱」页使用的关联账户。",
        rows: &[
            section("待办与置物"),
            toggle!("剪贴板历史记录", "在本机保留最近 30 条文字和固定内容，关闭后停止记录。", clipboard.enabled),
            section("天气"),
            toggle!("显示天气与扩展页", "在灵动岛中显示独立的「天气」页与扩展内容。", island.show_overview_tab),
            toggle!("天气监控", "在「天气」页显示当前天气和逐时预报。", weather.enabled),
            slider!("天气刷新间隔", "自动刷新天气数据的周期。", weather.refresh_interval_mins, 10, 120, 10, " 分钟", false),
            section("邮箱监控与整理"),
            toggle!(
                "后台邮箱验证码监控",
                "自动监听已启用的关联邮箱，收到验证码时在灵动岛弹出并支持一键复制。",
                mail.enabled
            ),
            toggle!("仅提醒验证码", "只对识别出一次性验证码的新邮件弹出提醒。", mail.otp_only_notify),
            toggle!(
                "同步邮件操作到邮箱",
                "开启后，收件箱中的标为已读/移入回收站会安全同步到 IMAP 服务器；关闭时仅在本机记录。",
                mail.sync_actions
            ),
            toggle!(
                "复制验证码后自动标为已读",
                "在灵动岛点击复制验证码后，自动将该邮件在服务器标记为已读。",
                mail.otp_auto_mark_seen
            ),
            toggle!(
                "同时监测垃圾箱验证码",
                "部分海外服务的验证码可能被误判进垃圾箱，开启后后台会顺带扫描 Junk/Spam。",
                mail.scan_junk
            ),
            slider!(
                "验证码自动遮罩时间",
                "验证码卡片显示后自动遮罩并隐藏的秒数（若邮件写了更短有效期则以更短者为准）。",
                mail.otp_auto_hide_secs,
                15,
                180,
                15,
                "秒",
                false
            ),
            slider!(
                "后台检查间隔",
                "后台轮询新邮件验证码的时间间隔。",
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
        description: "设置 AI 额度的显示方式与刷新间隔，并管理已添加的额度监控。",
        rows: &[
            toggle!(
                "AI 额度监控",
                "按需轮询已添加的 AI 额度监控数据源（默认关闭）。",
                quota.enabled
            ),
            toggle!(
                "显示剩余额度",
                "开启时显示剩余额度，关闭时显示已用额度。",
                quota.show_remaining
            ),
            slider!(
                "AI 额度轮询间隔",
                "刷新外部 AI 额度接口的周期。",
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
        description: "管理程序启动、隐私保护、扩展联动以及数据与日志维护。",
        rows: &[
            section("程序"),
            toggle!(
                "开机自动启动",
                "登录 Windows 后在后台启动 Lumi（微光）。",
                general.autostart
            ),
            toggle!(
                "高优先级提前自启",
                "需开启「开机自动启动」。登录时通过计划任务 LumiAutoStart 提前启动，注册成功后不显示在任务管理器的启动应用中。切换时可能需要管理员授权。",
                general.autostart_high_priority
            ),
            toggle!(
                "防截屏与录屏保护",
                "截屏、录屏或共享屏幕时自动隐藏 Lumi 悬浮组件。",
                general.exclude_from_capture
            ),
            toggle!(
                "OLED 屏幕防烧屏",
                "定期微移组件，减少 OLED 屏幕上的静态残影。",
                general.oled_pixel_shift
            ),
            toggle!(
                "全屏游戏时暂停动画",
                "全屏游戏时暂停桌面特效，减少资源占用。",
                general.game_mode_suspend
            ),
            section("扩展联动"),
            toggle!(
                "开启扩展联动",
                "允许外部小组件或浏览器扩展向 Lumi 发送状态信息。",
                plugins.enabled
            ),
            toggle!(
                "本机程序联动通道",
                "允许本机其他工具通过系统内部通道发送通知到灵动岛。",
                plugins.pipe_server
            ),
            toggle!(
                "浏览器网页音乐同步",
                "配合浏览器扩展，自动获取网页播放的歌名、封面与歌词。",
                plugins.wnp_enabled
            ),
            choice_row!(
                "网页音乐同步端口",
                "与浏览器插件配对的本机端口，如无冲突保持 8974 即可。",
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
                description: "",
                control: Control::OpenDataDirectory,
                presets: false,
            },
            Row {
                title: "查看运行日志",
                description: "在设置中心查看已有的运行日志。",
                control: Control::OpenDiagnostics,
                presets: false,
            },
            Row {
                title: "恢复全部主配置默认",
                description: "重置灵动岛、频谱、任务栏和通用设置。",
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
        assert_eq!([width.read(&config, 0), height.read(&config, 0)], [768, 360]);
        width.write(&mut config, 0, 800);
        assert_eq!((size.selected)(&config, 0), Some(3));
        assert_eq!(config.island.expanded_dimensions(), [800, 360]);
        (size.write)(&mut config, 0, 0);
        (size.write)(&mut config, 0, 3);
        assert_eq!(config.island.expanded_dimensions(), [800, 360]);

        page.reset(&mut config, 0);
        assert_eq!(config.island, Island::default());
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
        show_labels.write(&mut config, 1, true);
        assert_eq!(container(&config, 1).opacity, 0.0);
        assert!(!container(&config, 1).reflection);
        assert!(bar(&config, 1).show_labels);
        assert_eq!(first_bar, config.dock.bars[0]);
    }

    #[test]
    fn dock_lock_and_fallback_are_per_bar() {
        let mut config = AppConfig::default();
        config.dock.bars.push(DockBarConfig { id: "other".into(), ..Default::default() });
        for name in ["锁定布局", "断屏时临时移至主屏"] {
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
        assert_eq!(style.material, DockMaterial::AppleGlass);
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
    fn dock_material_choices_include_native_styles_and_grid_presets() {
        let mut config = AppConfig::default();
        let Control::Choices(material) = &TABS[DOCK_TAB].rows[1].control else {
            panic!("missing material choice");
        };
        for (index, expected) in [
            DockMaterial::ModularPills,
            DockMaterial::FrostedIsland,
            DockMaterial::PrismGlass,
            DockMaterial::AmbientAura,
            DockMaterial::MultiGrid,
        ].into_iter().enumerate() {
            (material.write)(&mut config, 0, index + 2);
            assert_eq!(container(&config, 0).material, expected);
        }
        assert_eq!((container(&config, 0).rows, container(&config, 0).columns), (2, Some(6)));
        container_mut(&mut config, 0).rows = 3;
        container_mut(&mut config, 0).columns = Some(4);
        (material.write)(&mut config, 0, 6);
        assert_eq!((container(&config, 0).rows, container(&config, 0).columns), (3, Some(4)));

        container_mut(&mut config, 0).rows = 1;
        (material.write)(&mut config, 0, 6);
        assert_eq!((container(&config, 0).rows, container(&config, 0).columns), (2, Some(4)));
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
        (choices("频谱屏幕").write)(&mut config, 0, 2);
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
        assert_eq!(config.visualizer.display, "secondary");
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
        assert_eq!(container(&config, 0).tint_rgb, Some([25, 50, 75]));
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
