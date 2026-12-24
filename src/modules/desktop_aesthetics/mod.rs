use std::time::{Duration, Instant};

use lumi_core::{
    config::AppConfig,
    event::{LumiEvent, SystemIndicatorEvent},
};
use windows::{
    Win32::{
        Foundation::{BOOL, HWND, LPARAM},
        System::SystemInformation::GetLocalTime,
        UI::WindowsAndMessaging::{
            EnumWindows, FindWindowExW, FindWindowW, IsWindowVisible, SW_HIDE, SW_SHOW, ShowWindow,
        },
    },
    core::w,
};

use crate::runtime::{FeatureModule, ModuleAction, RuntimeContext};

/// 显式触发一次桌面图标隐藏状态复查的模块命令名（如 Explorer 重启后）。
pub const ACTION_RECHECK_DESKTOP_ICONS: &str = "recheck_desktop_icons";

/// 启动、开启隐藏或 Explorer 重启后的高频复查窗口时长：
/// 覆盖旧实例退出 Drop 恢复、开机 Explorer 延迟就绪以及壁纸/WorkerW 重建竞态。
const ICON_RECHECK_BURST_DURATION: Duration = Duration::from_secs(15);
const ICON_RECHECK_BURST_INTERVAL: Duration = Duration::from_secs(1);
const ICON_RECHECK_STEADY_INTERVAL: Duration = Duration::from_secs(5);

/// 全局桌面美学与系统增强模块：
/// - 一键隐藏 Windows 原生桌面图标（关闭或进程退出时自动恢复可见性，确保随时可逆）
/// - 按昼夜时段自动切换深浅外观感知
/// - 系统音量/亮度/大小写 OSD 状态联动
pub struct DesktopAestheticsModule {
    want_hide_icons: bool,
    icons_hidden_by_lumi: bool,
    last_icon_check: Option<Instant>,
    icon_recheck_burst_until: Option<Instant>,
    auto_day_night: bool,
    last_day_mode: Option<bool>,
    last_day_check: Option<Instant>,
    osd_takeover: bool,
    last_osd_summary: Option<String>,
}

impl Default for DesktopAestheticsModule {
    fn default() -> Self {
        Self {
            want_hide_icons: false,
            icons_hidden_by_lumi: false,
            last_icon_check: None,
            icon_recheck_burst_until: None,
            auto_day_night: false,
            last_day_mode: None,
            last_day_check: None,
            osd_takeover: false,
            last_osd_summary: None,
        }
    }
}

impl DesktopAestheticsModule {
    fn icon_recheck_interval(&self, now: Instant) -> Duration {
        if !self.icons_hidden_by_lumi
            || self
                .icon_recheck_burst_until
                .is_some_and(|until| now < until)
        {
            ICON_RECHECK_BURST_INTERVAL
        } else {
            ICON_RECHECK_STEADY_INTERVAL
        }
    }

    fn should_recheck_icons(&self, now: Instant) -> bool {
        self.want_hide_icons
            && self
                .last_icon_check
                .is_none_or(|last| now.duration_since(last) >= self.icon_recheck_interval(now))
    }

    /// 复查桌面图标视图的实际可见状态；若仍可见则重新隐藏。
    fn enforce_desktop_icons_hidden(&mut self, now: Instant) {
        self.last_icon_check = Some(now);
        if ensure_desktop_icons_hidden() {
            self.icons_hidden_by_lumi = true;
        }
    }
}

impl Drop for DesktopAestheticsModule {
    fn drop(&mut self) {
        if self.icons_hidden_by_lumi {
            set_desktop_icons_visible(true);
            self.icons_hidden_by_lumi = false;
        }
    }
}

impl FeatureModule for DesktopAestheticsModule {
    fn id(&self) -> &'static str {
        "desktop_aesthetics"
    }

    fn on_config(
        &mut self,
        config: &AppConfig,
        _previous: Option<&AppConfig>,
        ctx: &mut RuntimeContext<'_>,
    ) {
        let now = Instant::now();
        let want_hide = config.aesthetics.hide_desktop_icons;
        let newly_enabled = want_hide && !self.want_hide_icons;
        self.want_hide_icons = want_hide;
        if want_hide {
            if newly_enabled || self.icon_recheck_burst_until.is_none() {
                self.icon_recheck_burst_until = Some(now + ICON_RECHECK_BURST_DURATION);
            }
            // 启动或配置重载时主动复查真实窗口可见性，避免仅凭本地布尔状态漏判。
            self.enforce_desktop_icons_hidden(now);
        } else {
            self.icon_recheck_burst_until = None;
            self.last_icon_check = None;
            if self.icons_hidden_by_lumi {
                set_desktop_icons_visible(true);
                self.icons_hidden_by_lumi = false;
            }
        }

        self.auto_day_night = config.aesthetics.auto_day_night_theme;
        self.osd_takeover = config.aesthetics.osd_takeover_volume_brightness;

        if self.auto_day_night {
            let is_day = is_local_daytime();
            if self.last_day_mode != Some(is_day) {
                self.last_day_mode = Some(is_day);
                ctx.emit(LumiEvent::WallpaperThemeChanged(Some(is_day)));
            }
            self.last_day_check = Some(Instant::now());
        } else if self.last_day_mode.is_some() {
            self.last_day_mode = None;
            self.last_day_check = None;
            ctx.emit(LumiEvent::WallpaperThemeChanged(None));
        }
    }

    fn on_event(&mut self, event: &LumiEvent, _ctx: &mut RuntimeContext<'_>) {
        if !self.osd_takeover {
            return;
        }
        if let LumiEvent::SystemIndicator(indicator) = event {
            let summary = match indicator {
                SystemIndicatorEvent::Volume { level, muted } => {
                    if *muted {
                        "静音".to_owned()
                    } else {
                        format!("音量 {}%", (level * 100.0).round() as u32)
                    }
                }
                SystemIndicatorEvent::CapsLock(on) => {
                    if *on {
                        "大写锁定已开启".to_owned()
                    } else {
                        "大写锁定已关闭".to_owned()
                    }
                }
                SystemIndicatorEvent::ImeChinese(zh) => {
                    if *zh {
                        "中文输入".to_owned()
                    } else {
                        "英文输入".to_owned()
                    }
                }
                SystemIndicatorEvent::Power {
                    on_ac,
                    battery_percent,
                } => format!(
                    "{}{}",
                    if *on_ac { "已接通电源" } else { "电池供电" },
                    battery_percent
                        .map(|p| format!(" {p}%"))
                        .unwrap_or_default()
                ),
            };
            self.last_osd_summary = Some(summary);
        }
    }

    fn on_action(&mut self, action: &ModuleAction, _ctx: &mut RuntimeContext<'_>) -> bool {
        if let ModuleAction::Command { target, name } = action
            && *target == self.id()
            && name == ACTION_RECHECK_DESKTOP_ICONS
        {
            if self.want_hide_icons {
                let now = Instant::now();
                self.icon_recheck_burst_until = Some(now + ICON_RECHECK_BURST_DURATION);
                self.enforce_desktop_icons_hidden(now);
            }
            return true;
        }
        false
    }

    fn tick_and_render(&mut self, now: Instant, ctx: &mut RuntimeContext<'_>) -> bool {
        if self.should_recheck_icons(now) {
            self.enforce_desktop_icons_hidden(now);
        }
        if self.auto_day_night
            && self
                .last_day_check
                .is_none_or(|last| now.duration_since(last) >= Duration::from_secs(60))
        {
            self.last_day_check = Some(now);
            let is_day = is_local_daytime();
            if self.last_day_mode != Some(is_day) {
                self.last_day_mode = Some(is_day);
                ctx.emit(LumiEvent::WallpaperThemeChanged(Some(is_day)));
            }
        }
        false
    }
}

/// 07:00..=18:59 视为白天浅色时段，其余视为夜间深色时段。
fn is_local_daytime() -> bool {
    let time = unsafe { GetLocalTime() };
    (7..19).contains(&time.wHour)
}

/// 查找承载桌面图标列表的窗口（优先 `SHELLDLL_DefView` 下的 `SysListView32`，兼容 Win10 与 Win11 24H2/25H2）。
fn find_desktop_icon_view() -> Option<HWND> {
    unsafe {
        let mut def_view = HWND::default();
        if let Ok(progman) = FindWindowW(w!("Progman"), None)
            && let Ok(view) = FindWindowExW(progman, None, w!("SHELLDLL_DefView"), None)
            && !view.0.is_null()
        {
            def_view = view;
        }
        if def_view.0.is_null() {
            unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
                if let Ok(view) = unsafe { FindWindowExW(hwnd, None, w!("SHELLDLL_DefView"), None) }
                    && !view.0.is_null()
                {
                    let target = unsafe { &mut *(lparam.0 as *mut HWND) };
                    *target = view;
                    return BOOL(0);
                }
                BOOL(1)
            }
            let _ = EnumWindows(Some(enum_proc), LPARAM((&mut def_view as *mut HWND) as isize));
        }
        if def_view.0.is_null() {
            return None;
        }
        // 优先隐藏 SysListView32（FolderView），仅隐藏图标本身且保留桌面右键菜单。
        if let Ok(list_view) = FindWindowExW(def_view, None, w!("SysListView32"), None)
            && !list_view.0.is_null()
        {
            return Some(list_view);
        }
        Some(def_view)
    }
}

/// 确认桌面图标视图处于隐藏状态：仅在实际仍可见时调用 `ShowWindow(SW_HIDE)`，减少无效窗口消息。
fn ensure_desktop_icons_hidden() -> bool {
    let Some(view) = find_desktop_icon_view() else {
        return false;
    };
    unsafe {
        if IsWindowVisible(view).as_bool() {
            let _ = ShowWindow(view, SW_HIDE);
        }
    }
    true
}

fn set_desktop_icons_visible(visible: bool) -> bool {
    let Some(view) = find_desktop_icon_view() else {
        return false;
    };
    unsafe {
        let _ = ShowWindow(view, if visible { SW_SHOW } else { SW_HIDE });
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recheck_disabled_when_config_off() {
        let module = DesktopAestheticsModule::default();
        assert!(!module.should_recheck_icons(Instant::now()));
    }

    #[test]
    fn recheck_uses_burst_interval_during_startup_or_before_first_hide() {
        let start = Instant::now();
        let mut module = DesktopAestheticsModule::default();
        module.want_hide_icons = true;
        module.icons_hidden_by_lumi = true;
        module.last_icon_check = Some(start);
        module.icon_recheck_burst_until = Some(start + ICON_RECHECK_BURST_DURATION);

        assert!(!module.should_recheck_icons(start + Duration::from_millis(500)));
        assert!(module.should_recheck_icons(start + ICON_RECHECK_BURST_INTERVAL));

        // 突发复查窗口结束后切回常态低频复查。
        let after_burst = start + ICON_RECHECK_BURST_DURATION + Duration::from_secs(1);
        module.last_icon_check = Some(after_burst);
        assert!(!module.should_recheck_icons(after_burst + Duration::from_secs(2)));
        assert!(module.should_recheck_icons(after_burst + ICON_RECHECK_STEADY_INTERVAL));

        // 若尚未成功定位并隐藏图标视图，即使超过突发窗口仍保持 1 秒重试。
        // 同时保持 icons_hidden_by_lumi = false，避免测试结束 Drop 时触碰真实桌面窗口。
        module.icons_hidden_by_lumi = false;
        assert!(module.should_recheck_icons(after_burst + ICON_RECHECK_BURST_INTERVAL));
    }
}
