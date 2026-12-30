//! 两个编辑入口共用的局部撤销与磁盘合并。历史只驻留内存，不把待办写入额外文件。
use lumi_core::{
    config::{AppConfig, ConfigResult, DesktopWidgets, normalize_surface_material_key},
    desktop_layout::{self as layout, MATERIALS, WidgetSizeClass},
    display::Monitor,
};
use std::{
    fs::File,
    io,
    path::Path,
    time::{Duration, Instant},
};

pub(crate) fn write_guard(path: &Path) -> io::Result<File> {
    // 主文件会原子替换，锁必须落在独立且稳定的文件上。仅在工作线程持有。
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.with_extension("widgets.lock"))?;
    file.lock()?;
    Ok(file)
}

#[cfg(test)]
pub(crate) fn save(
    path: &Path,
    base: &DesktopWidgets,
    draft: &DesktopWidgets,
) -> ConfigResult<AppConfig> {
    let _guard = write_guard(path)?;
    let mut disk = AppConfig::load(path)?;
    let merged = merge(base, draft, &disk.widgets)?;
    if merged != disk.widgets {
        disk.widgets = merged;
        disk.save(path)?;
    }
    Ok(disk)
}

/// 桌面组件编辑模式及独立属性浮窗共用的关联配置视图（不改变 `config.toml` 结构）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WidgetExtras {
    pub glass_blur_strength: u32,
    pub auto_day_night_theme: bool,
    pub weather_location_mode: String,
    pub weather_city: String,
    pub weather_temp_unit: String,
    pub weather_wind_unit: String,
    pub weather_refresh_interval_mins: u32,
    pub weather_enable_aqi: bool,
    pub devices_low_battery_threshold: u32,
    pub devices_poll_interval_secs: u32,
    pub devices_show_offline: bool,
    pub devices_show_earbuds_detail: bool,
}

impl WidgetExtras {
    pub(crate) fn from_config(config: &AppConfig) -> Self {
        Self {
            glass_blur_strength: config.aesthetics.glass_blur_strength.min(100),
            auto_day_night_theme: config.aesthetics.auto_day_night_theme,
            weather_location_mode: config.weather.location_mode.clone(),
            weather_city: config.weather.city.clone(),
            weather_temp_unit: config.weather.temp_unit.clone(),
            weather_wind_unit: config.weather.wind_unit.clone(),
            weather_refresh_interval_mins: config.weather.refresh_interval_mins,
            weather_enable_aqi: config.weather.enable_aqi,
            devices_low_battery_threshold: config.devices.low_battery_threshold.clamp(10, 50),
            devices_poll_interval_secs: config.devices.poll_interval_secs,
            devices_show_offline: config.devices.show_offline_devices,
            devices_show_earbuds_detail: config.devices.show_earbuds_detail,
        }
    }
}

/// 按字段三方合并 `WidgetExtras` 到目标 `AppConfig`，仅写入用户在当前草稿中修改过的字段。
pub(crate) fn merge_extras(
    base: &WidgetExtras,
    draft: &WidgetExtras,
    disk: &mut AppConfig,
) -> io::Result<()> {
    fn field<T: PartialEq + Clone>(base: &T, draft: &T, out: &mut T) -> io::Result<()> {
        if draft != base {
            if out != base && out != draft {
                return Err(io::Error::other("同一项已在其他窗口修改"));
            }
            out.clone_from(draft);
        }
        Ok(())
    }
    field(
        &base.glass_blur_strength,
        &draft.glass_blur_strength,
        &mut disk.aesthetics.glass_blur_strength,
    )?;
    field(
        &base.auto_day_night_theme,
        &draft.auto_day_night_theme,
        &mut disk.aesthetics.auto_day_night_theme,
    )?;
    field(
        &base.weather_location_mode,
        &draft.weather_location_mode,
        &mut disk.weather.location_mode,
    )?;
    field(
        &base.weather_temp_unit,
        &draft.weather_temp_unit,
        &mut disk.weather.temp_unit,
    )?;
    field(
        &base.weather_wind_unit,
        &draft.weather_wind_unit,
        &mut disk.weather.wind_unit,
    )?;
    field(
        &base.weather_refresh_interval_mins,
        &draft.weather_refresh_interval_mins,
        &mut disk.weather.refresh_interval_mins,
    )?;
    field(
        &base.weather_enable_aqi,
        &draft.weather_enable_aqi,
        &mut disk.weather.enable_aqi,
    )?;
    field(
        &base.devices_low_battery_threshold,
        &draft.devices_low_battery_threshold,
        &mut disk.devices.low_battery_threshold,
    )?;
    field(
        &base.devices_poll_interval_secs,
        &draft.devices_poll_interval_secs,
        &mut disk.devices.poll_interval_secs,
    )?;
    field(
        &base.devices_show_offline,
        &draft.devices_show_offline,
        &mut disk.devices.show_offline_devices,
    )?;
    field(
        &base.devices_show_earbuds_detail,
        &draft.devices_show_earbuds_detail,
        &mut disk.devices.show_earbuds_detail,
    )?;
    Ok(())
}

pub(crate) fn save_with_extras(
    path: &Path,
    base: &DesktopWidgets,
    draft: &DesktopWidgets,
    base_extras: &WidgetExtras,
    draft_extras: &WidgetExtras,
) -> ConfigResult<AppConfig> {
    let _guard = write_guard(path)?;
    let mut disk = AppConfig::load(path)?;
    let before = disk.clone();
    let merged = merge(base, draft, &disk.widgets)?;
    disk.widgets = merged;
    merge_extras(base_extras, draft_extras, &mut disk)?;
    if disk != before {
        disk.save(path)?;
    }
    Ok(disk)
}

// 位置与屏幕共同描述一次移动，待办没有稳定 ID，整组比较以防误删另一项。
pub(crate) fn merge(
    base: &DesktopWidgets,
    draft: &DesktopWidgets,
    latest: &DesktopWidgets,
) -> io::Result<DesktopWidgets> {
    let mut out = latest.clone();
    fn field<T: PartialEq + Clone>(base: &T, draft: &T, out: &mut T) -> io::Result<()> {
        if draft != base {
            if out != base && out != draft {
                return Err(io::Error::other("同一项已在其他窗口修改"));
            }
            out.clone_from(draft);
        }
        Ok(())
    }
    macro_rules! fields {
        ($a:ident,$b:ident,$c:ident,$($key:ident),+) => {
            $(field(&$a.$key, &$b.$key, &mut $c.$key)?;)+
        };
    }
    fields!(
        base,
        draft,
        out,
        enabled,
        monitor,
        fullscreen_pause,
        clock_enabled,
        clock_style,
        clock_x_pct,
        clock_y_pct,
        clock_scale,
        clock_show_seconds,
        clock_show_date,
        lyric_card_enabled,
        lyric_card_x_pct,
        lyric_card_y_pct,
        system_ring_enabled,
        system_ring_x_pct,
        system_ring_y_pct,
        countdown_enabled,
        countdown_title,
        countdown_target_date,
        countdown_items,
        countdown_active_index,
        countdown_x_pct,
        countdown_y_pct,
        calendar_enabled,
        weather_enabled,
        battery_enabled,
        todo_enabled,
        companion_enabled,
        lyrics_widget_enabled,
        lyrics_widget_show_controls,
        lyrics_widget_style,
        material,
        ambient,
        theme_mode,
        avoid,
        layouts,
        adaptive_ink,
        todos
    );
    // 追加实例会改变可引用的索引集合。并发追加拒绝合并，既有独立实例按槽位检测冲突。
    if base.instances.len() == draft.instances.len() && out.instances.len() >= base.instances.len()
    {
        for ((a, b), c) in base
            .instances
            .iter()
            .zip(&draft.instances)
            .zip(&mut out.instances)
        {
            field(a, b, c)?;
        }
    } else {
        field(&base.instances, &draft.instances, &mut out.instances)?;
    }
    for (i, c) in out.cards.iter_mut().enumerate() {
        let a = &base.cards[i];
        let b = &draft.cards[i];
        if c.locked
            && !a.locked
            && (a.center != b.center
                || a.monitor != b.monitor
                || a.scale != b.scale
                || (i == 0 && base.clock_scale != draft.clock_scale))
        {
            return Err(io::Error::other("组件已在其他窗口锁定"));
        }
        let mut position = (c.center, c.monitor.clone());
        field(
            &(a.center, a.monitor.clone()),
            &(b.center, b.monitor.clone()),
            &mut position,
        )?;
        (c.center, c.monitor) = position;
        fields!(
            a,
            b,
            c,
            locked,
            scale,
            material,
            opacity,
            hide_done,
            size_class,
            style_variant,
            glass_intensity,
            theme_mode,
            ambient
        );
    }
    Ok(out)
}

// 独立浮窗只编辑组件，桌面编辑事务还要原子恢复手动锁态与关联设置。
type Snapshot = (DesktopWidgets, Vec<bool>, Option<WidgetExtras>);

#[derive(Default)]
pub(crate) struct History {
    past: Vec<Snapshot>,
    future: Vec<Snapshot>,
    group: Option<(String, usize, Instant)>,
}

impl History {
    pub(crate) fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }
    pub(crate) fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    pub(crate) fn record(
        &mut self,
        old: DesktopWidgets,
        new: &DesktopWidgets,
        key: &str,
        index: usize,
    ) {
        self.record_state((old, Vec::new(), None), (new, &[], None), key, index);
    }

    pub(crate) fn end_group(&mut self) {
        self.group = None;
    }

    pub(crate) fn record_state(
        &mut self,
        old: Snapshot,
        new: (&DesktopWidgets, &[bool], Option<&WidgetExtras>),
        key: &str,
        index: usize,
    ) {
        if old.0 == *new.0 && old.1.as_slice() == new.1 && old.2.as_ref() == new.2 {
            return;
        }
        let continuous = matches!(key, "opacity" | "resize" | "event" | "glass" | "card-glass" | "global-glass" | "dev-low");
        let join = continuous
            && self.group.as_ref().is_some_and(|(k, i, t)| {
                k == key && *i == index && t.elapsed() < Duration::from_millis(550)
            });
        if !join {
            if self.past.len() == 40 {
                self.past.remove(0);
            }
            self.past.push(old);
        }
        self.future.clear();
        self.group = continuous.then(|| (key.into(), index, Instant::now()));
    }

    pub(crate) fn step(&mut self, current: &mut DesktopWidgets, redo: bool) {
        let mut locks = Vec::new();
        self.step_state(current, &mut locks, None, redo);
    }

    pub(crate) fn step_state(
        &mut self,
        current: &mut DesktopWidgets,
        current_locks: &mut Vec<bool>,
        extras: Option<&mut WidgetExtras>,
        redo: bool,
    ) {
        self.group = None;
        let (from, to) = if redo {
            (&mut self.future, &mut self.past)
        } else {
            (&mut self.past, &mut self.future)
        };
        if let Some((next, next_locks, next_extras)) = from.pop() {
            to.push((
                std::mem::replace(current, next),
                std::mem::replace(current_locks, next_locks),
                extras.zip(next_extras).map(|(dst, src)| std::mem::replace(dst, src)),
            ));
        }
    }
}

pub(crate) fn screen_labels(monitors: &[Monitor]) -> slint::ModelRc<slint::SharedString> {
    let mut names = vec![slint::SharedString::from("跟随默认屏幕")];
    names.extend(monitors.iter().enumerate().map(|(i, m)| {
        format!(
            "{} · {} × {}{}",
            i + 1,
            m.work.right - m.work.left,
            m.work.bottom - m.work.top,
            if m.primary { " 主屏" } else { "" }
        )
        .into()
    }));
    slint::ModelRc::new(slint::VecModel::from(names))
}

pub(crate) fn screen_choice(monitors: &[Monitor], name: Option<&str>) -> i32 {
    match name {
        None => 0,
        Some(name) => monitors
            .iter()
            .position(|m| m.matches_name(name))
            .map_or(-1, |i| i as i32 + 1),
    }
}

/// 将任意历史/别名材质键映射到 `MATERIALS` 的规范索引（`follow/liquid_glass/acrylic/mica/metal/paper/obsidian/borderless`）。
pub(crate) fn canonical_material_index(raw: &str) -> i32 {
    let key = match raw.trim().to_ascii_lowercase().as_str() {
        "" | "follow" => "follow",
        other => normalize_surface_material_key(other),
    };
    MATERIALS.iter().position(|m| *m == key).unwrap_or(0) as i32
}

/// 解析卡片实际生效材质后，判断是否需要显示背景不透明度滑块。
pub(crate) fn effective_shows_opacity(card_mat: &str, global_mat: &str) -> bool {
    let effective = if card_mat == "follow" {
        global_mat
    } else {
        card_mat
    };
    normalize_surface_material_key(effective) != "borderless"
}

/// 仅液态玻璃与 Win11 亚克力受玻璃感（通透度与折射强度）调控。
pub(crate) fn effective_shows_glass(card_mat: &str, global_mat: &str) -> bool {
    let effective = if card_mat == "follow" {
        global_mat
    } else {
        card_mat
    };
    matches!(
        normalize_surface_material_key(effective),
        "glass" | "liquid_glass" | "acrylic"
    )
}

pub(crate) fn material_label_cn(raw: &str) -> &'static str {
    match normalize_surface_material_key(raw) {
        "glass" => "毛玻璃",
        "solid" => "实色",
        "liquid_glass" => "液态玻璃",
        "acrylic" => "Win11 亚克力",
        "mica" => "哑光云母",
        "metal" => "阳极金属",
        "paper" => "墨水暖纸",
        "obsidian" => "暗夜黑曜",
        "borderless" => "无界悬浮",
        _ => "液态玻璃",
    }
}

pub(crate) fn material_display_label(card_mat: &str, global_mat: &str) -> String {
    if card_mat.trim().is_empty() || card_mat == "follow" {
        format!("跟随全局 · {}", material_label_cn(global_mat))
    } else {
        material_label_cn(card_mat).to_owned()
    }
}

pub(crate) fn size_class_dim_text(cfg: &DesktopWidgets, slot: usize) -> String {
    let [w, h] = cfg.base_size(slot);
    format!("{} × {}", w.round() as i32, h.round() as i32)
}

pub(crate) fn weather_interval_index(mins: u32) -> i32 {
    if mins <= 15 {
        0
    } else if mins <= 30 {
        1
    } else {
        2
    }
}

pub(crate) fn weather_interval_value(idx: usize) -> u32 {
    match idx {
        0 => 15,
        1 => 30,
        _ => 60,
    }
}

pub(crate) fn devices_poll_index(secs: u32) -> i32 {
    if secs <= 60 {
        0
    } else if secs <= 120 {
        1
    } else if secs <= 240 {
        2
    } else {
        3
    }
}

pub(crate) fn devices_poll_value(idx: usize) -> u32 {
    match idx {
        0 => 60,
        1 => 120,
        2 => 240,
        _ => 600,
    }
}

/// 明暗外观三态映射：`0` = 跟随，`1` = 白色，`2` = 暗色。
pub(crate) fn theme_mode_index(raw: Option<&str>) -> i32 {
    match raw.map(str::trim).unwrap_or_default().to_ascii_lowercase().as_str() {
        "light" => 1,
        "dark" => 2,
        _ => 0,
    }
}

pub(crate) fn theme_mode_key(idx: i32) -> Option<&'static str> {
    match idx {
        1 => Some("light"),
        2 => Some("dark"),
        _ => None,
    }
}

/// 显式来源与旧版空值分开，首次打开不得把历史昼夜或壁纸组合覆盖为应用模式。
pub(crate) fn global_theme_index(cfg: &DesktopWidgets, day_night: bool) -> i32 {
    match cfg.theme_mode.as_str() {
        "apps" => 0,
        "wallpaper" => 3,
        "day-night" => 4,
        "" | "follow" if cfg.adaptive_ink => 3,
        "" | "follow" if day_night => 4,
        raw => theme_mode_index(Some(raw)),
    }
}

pub(crate) fn global_theme_key(index: i32) -> &'static str {
    match index {
        1 => "light",
        2 => "dark",
        3 => "wallpaper",
        4 => "day-night",
        _ => "apps",
    }
}

/// 单卡片静默环境态三态映射：`0` = 跟随全局，`1` = 开启，`2` = 关闭。
pub(crate) fn ambient_mode_index(mode: Option<bool>) -> i32 {
    match mode {
        Some(true) => 1,
        Some(false) => 2,
        None => 0,
    }
}

pub(crate) fn ambient_mode_value(index: i32) -> Option<bool> {
    match index {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

pub(crate) fn size_class_label(kind: usize, sc: WidgetSizeClass) -> &'static str {
    if kind == 4 {
        return match sc {
            WidgetSizeClass::Small => "今日撕页",
            WidgetSizeClass::Square => "月历视图",
            WidgetSizeClass::Medium => "中卡",
            WidgetSizeClass::Wide => "宽卡",
            WidgetSizeClass::Banner => "横条",
        };
    }
    match sc {
        WidgetSizeClass::Small => "小卡",
        WidgetSizeClass::Medium => "中卡",
        WidgetSizeClass::Square => "大卡",
        WidgetSizeClass::Wide => "宽卡",
        WidgetSizeClass::Banner => "横条",
    }
}

pub(crate) fn size_class_labels(kind: usize) -> slint::ModelRc<slint::SharedString> {
    let items: Vec<slint::SharedString> = layout::supported_size_classes(kind)
        .iter()
        .map(|&sc| size_class_label(kind, sc).into())
        .collect();
    slint::ModelRc::new(slint::VecModel::from(items))
}

pub(crate) fn active_size_class_index(cfg: &DesktopWidgets, slot: usize) -> i32 {
    let kind = cfg.kind(slot);
    let current = cfg.effective_size_class(slot);
    layout::supported_size_classes(kind)
        .iter()
        .position(|&sc| sc == current)
        .unwrap_or(0) as i32
}

pub(crate) fn apply_size_class(cfg: &mut DesktopWidgets, slot: usize, opt_idx: usize) -> bool {
    let kind = cfg.kind(slot);
    let Some(&sc) = layout::supported_size_classes(kind).get(opt_idx) else {
        return false;
    };
    cfg.card_mut(slot).size_class = Some(sc);
    true
}

pub(crate) fn style_variant_options(kind: usize) -> &'static [(&'static str, &'static str)] {
    match kind {
        0 => &[
            ("minimal_poster", "巨幕极简"),
            ("mechanical_flip", "机械翻页"),
            ("swiss_analog", "瑞士表盘"),
            ("editorial_serif", "杂志衬线"),
            ("digital", "数码时钟"),
        ],
        1 => &[
            ("vinyl", "黑胶唱片"),
            ("frosted_album", "磨砂封面"),
            ("lyric_focus", "歌词焦点"),
            ("disc", "圆形封面"),
        ],
        2 => &[
            ("sparkline", "微趋势曲线"),
            ("precision_gauge", "精密仪表"),
        ],
        3 => &[
            ("milestone", "仪式感排版"),
            ("days_badge", "剩余天数角标"),
            ("ticket_stamp", "票根日戳"),
        ],
        4 => &[
            ("tear_page", "纸感排版"),
            ("week_strip", "横向周历"),
            ("month_ring", "环形月历"),
        ],
        5 => &[
            ("solar_arc", "精修标准"),
            ("temp_badge", "温度角标"),
            ("dual_metric", "当前与体感双栏"),
            ("silhouette", "天气剪影窗"),
        ],
        6 => &[
            ("device_rack", "精修标准"),
            ("lowest_bar", "最低电量优先条"),
            ("power_rings", "同心电量环"),
        ],
        7 => &[
            ("clean_list", "轻量清单"),
            ("focus_first", "首项专注"),
            ("progress_ring", "完成比例圆盘"),
        ],
        9 => &[
            ("card", "流体方卡"),
            ("split", "专辑双栏"),
            ("vinyl", "黑胶唱片"),
            ("borderless", "极简无界"),
            ("orbit", "星轨"),
            ("ticket", "票根"),
            ("cassette", "磁带"),
        ],
        10 => &[
            ("ring", "极简圆环"),
            ("flip", "数字倒计时"),
        ],
        11 => &[
            ("paper", "纸感便签"),
            ("minimal", "极简纯字"),
        ],
        12 => &[
            ("fullbleed", "无边画框"),
            ("polaroid", "留白拍立得"),
        ],
        13 => &[("bars", "极简滑条")],
        14 => &[("default", "精修标准")],
        15 => &[("default", "物流路线")],
        16 => &[("default", "水位刻度")],
        17 => &[("default", "收件箱摘要")],
        _ => &[],
    }
}

pub(crate) const LYRIC_EFFECTS: &[(&str, &str)] = &[
    ("双行", "dual"), ("聚焦", "focus"), ("流体", "fluid"), ("弹跳", "kinetic"),
    ("竖排", "editorial"), ("黑胶", "vinyl_ribbon"), ("电影", "cinema"),
    ("打字机", "typewriter"), ("聚光词", "spotlight"), ("阶梯", "staircase"),
];

pub(crate) fn lyric_effect_index(cfg: &DesktopWidgets) -> i32 {
    LYRIC_EFFECTS.iter().position(|(_, id)| *id == cfg.lyrics_widget_style).unwrap_or(2) as i32
}

pub(crate) fn lyric_effect_labels() -> slint::ModelRc<slint::SharedString> {
    let labels: Vec<slint::SharedString> = LYRIC_EFFECTS.iter().map(|(label,_)| (*label).into()).collect();
    slint::ModelRc::new(slint::VecModel::from(labels))
}

pub(crate) fn apply_lyric_option(cfg: &mut DesktopWidgets, slot: usize, action: &str, n: usize) -> bool {
    if slot >= cfg.slot_count() || cfg.kind(slot) != layout::LYRICS_WIDGET_INDEX { return false; }
    match action {
        "lyric-effect" => {
            let Some(&(_, id)) = LYRIC_EFFECTS.get(n) else { return false };
            cfg.lyrics_widget_style = id.into();
        }
        "lyric-controls" if n <= 1 => cfg.lyrics_widget_show_controls = n == 1,
        _ => return false,
    }
    true
}

pub(crate) fn style_variant_labels(kind: usize) -> slint::ModelRc<slint::SharedString> {
    let items: Vec<slint::SharedString> = style_variant_options(kind)
        .iter()
        .map(|(_, label)| (*label).into())
        .collect();
    slint::ModelRc::new(slint::VecModel::from(items))
}

pub(crate) fn active_style_variant_index(cfg: &DesktopWidgets, slot: usize) -> i32 {
    let kind = cfg.kind(slot);
    let opts = style_variant_options(kind);
    if opts.is_empty() {
        return 0;
    }
    let raw = cfg.effective_style_variant(slot);
    let normalized = if raw == "precision_gauges" {
        "precision_gauge"
    } else {
        raw
    };
    opts.iter()
        .position(|(key, _)| *key == normalized)
        .unwrap_or(0) as i32
}

pub(crate) fn apply_style_variant(cfg: &mut DesktopWidgets, slot: usize, opt_idx: usize) -> bool {
    let kind = cfg.kind(slot);
    let Some(&(key, _)) = style_variant_options(kind).get(opt_idx) else {
        return false;
    };
    cfg.card_mut(slot).style_variant = Some(key.into());
    if kind == 0 {
        let legacy = match key {
            "mechanical_flip" => "flip_card",
            "editorial_serif" => "serif",
            "swiss_analog" => "swiss_analog",
            _ => "modern",
        };
        if slot >= layout::COUNT && slot < cfg.slot_count() {
            cfg.instances[slot - layout::COUNT].clock_style = legacy.into();
        } else {
            cfg.clock_style = legacy.into();
        }
    }
    true
}

pub(crate) fn widget_hint_text(kind: usize) -> &'static str {
    match kind {
        0 => "巨幕、翻页、瑞士表盘与衬线 4 种表盘实时生效；秒数与日期可独立开关。",
        1 => "中/大卡支持桌面直接切歌与播放暂停；大卡额外展示同步歌词。",
        2 => "仅渲染真实有效传感器，自动隐藏未接入项，支持趋势曲线与精密仪表。",
        3 => "小卡专注单事件倒计时，中/大卡联动展示本周待办备忘。",
        4 => "小卡显示今日撕页，大卡切换高对齐月视图并支持桌面翻月/回今日。",
        5 => "实时同步当地天气、太阳轨迹弧线与体感湿度风速，断网时保留上次更新。",
        6 => "自动显示在线蓝牙/无线外设电量与充电状态，低电量柔和提醒。",
        9 => "每张卡片可单独选择外观。歌词效果和播控栏应用到所有歌词卡片。",
        7 => "支持桌面直接点击勾选完成或隐藏已完成项，增删条目实时同步。",
        8 => "自动跟随当前激活人格与灵动岛状态，切换主题包保留开关与位置。",
        10 => "本地专注计时器，支持开始、暂停、续计与休息切换；切屏不重置。",
        11 => "独立保存的桌面便签，多实例互不覆盖；导出主题时自动排除正文。",
        12 => "仅访问用户选定相册目录，隐藏时自动暂停轮播。",
        13 => "按应用会话调整音量与静音，无音频会话时保持空态。",
        14 => "只读显示所选渠道剩余额度与重置时间，不展示账号或密钥。",
        15 => "脱敏展示物流节点，隐藏完整单号与取件码。",
        16 => "按日记录饮水量并支持自定义目标，提醒可关闭。",
        17 => "按邮箱汇总未读数与摘要，默认隐藏邮件正文。",
        _ => "调整规格、样式、材质与位置后将即时应用到桌面组件。",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widget_merge_preserves_external_fields_and_detects_conflicts() {
        let base = DesktopWidgets::default();
        let mut draft = base.clone();
        draft.cards[8].opacity = 57;
        let mut disk = base.clone();
        disk.cards[8].center = Some([345, 456]);
        let merged = merge(&base, &draft, &disk).unwrap();
        assert_eq!(merged.cards[8].center, disk.cards[8].center);
        assert_eq!(merged.cards[8].opacity, 57);
        disk.cards[8].opacity = 90;
        assert!(merge(&base, &draft, &disk).is_err());
        draft = base.clone();
        draft.cards[8].monitor = Some("B".into());
        assert!(merge(&base, &draft, &disk).is_err());

        // 验证 size_class / style_variant / glass_intensity 并发保留及冲突检测
        let mut s_draft = base.clone();
        s_draft.cards[0].size_class = Some(WidgetSizeClass::Wide);
        s_draft.cards[0].style_variant = Some("swiss_analog".into());
        s_draft.cards[0].glass_intensity = Some(82);
        s_draft.cards[0].theme_mode = Some("dark".into());
        s_draft.theme_mode = "light".into();
        let mut s_disk = base.clone();
        s_disk.cards[0].opacity = 72;
        let s_merged = merge(&base, &s_draft, &s_disk).unwrap();
        assert_eq!(s_merged.cards[0].opacity, 72);
        assert_eq!(s_merged.cards[0].size_class, Some(WidgetSizeClass::Wide));
        assert_eq!(
            s_merged.cards[0].style_variant.as_deref(),
            Some("swiss_analog")
        );
        assert_eq!(s_merged.cards[0].glass_intensity, Some(82));
        assert_eq!(s_merged.cards[0].theme_mode.as_deref(), Some("dark"));
        assert_eq!(s_merged.theme_mode, "light");
        s_disk.cards[0].style_variant = Some("editorial_serif".into());
        assert!(merge(&base, &s_draft, &s_disk).is_err());

        // 验证 WidgetExtras 三方合并与冲突检测
        let cfg = AppConfig::default();
        let ex_base = WidgetExtras::from_config(&cfg);
        let mut ex_draft = ex_base.clone();
        ex_draft.glass_blur_strength = 78;
        ex_draft.weather_temp_unit = "fahrenheit".into();
        let mut ex_disk = cfg.clone();
        ex_disk.devices.low_battery_threshold = 30;
        merge_extras(&ex_base, &ex_draft, &mut ex_disk).unwrap();
        assert_eq!(ex_disk.aesthetics.glass_blur_strength, 78);
        assert_eq!(ex_disk.weather.temp_unit, "fahrenheit");
        assert_eq!(ex_disk.devices.low_battery_threshold, 30);
        ex_disk.weather.temp_unit = "kelvin".into();
        assert!(merge_extras(&ex_base, &ex_draft, &mut ex_disk).is_err());
    }

    #[test]
    fn widget_history_groups_drag_and_invalidates_redo() {
        let mut h = History::default();
        let mut cfg = DesktopWidgets::default();
        let initial = cfg.clone();
        for opacity in [62, 55, 30] {
            let old = cfg.clone();
            cfg.cards[7].opacity = opacity;
            h.record(old, &cfg, "opacity", 7);
        }
        h.step(&mut cfg, false);
        assert_eq!(cfg, initial);
        h.step(&mut cfg, true);
        assert_eq!(cfg.cards[7].opacity, 30);
        h.step(&mut cfg, false);
        cfg.cards[7].locked = true;
        h.record(initial, &cfg, "lock", 7);
        assert!(!h.can_redo());
    }

    #[test]
    fn lyric_card_variants_and_effects_apply() {
        let ids: Vec<_> = style_variant_options(9).iter().map(|(id, _)| *id).collect();
        for id in ["orbit", "ticket", "cassette"] {
            assert!(ids.contains(&id), "{id}");
        }
        let mut cfg = DesktopWidgets::default();
        let slot = (0..cfg.slot_count())
            .find(|&i| cfg.kind(i) == layout::LYRICS_WIDGET_INDEX)
            .expect("lyrics slot");
        for id in ["typewriter", "spotlight", "staircase"] {
            let n = LYRIC_EFFECTS.iter().position(|(_, e)| *e == id).unwrap();
            assert!(apply_lyric_option(&mut cfg, slot, "lyric-effect", n));
            assert_eq!(cfg.lyrics_widget_style, id);
            assert_eq!(lyric_effect_index(&cfg), n as i32);
        }
        assert!(apply_lyric_option(&mut cfg, slot, "lyric-controls", 1));
        assert!(cfg.lyrics_widget_show_controls);
        assert!(!apply_lyric_option(&mut cfg, slot, "lyric-controls", 2));
        assert!(!apply_lyric_option(&mut cfg, slot, "lyric-effect", 99));
    }
}
