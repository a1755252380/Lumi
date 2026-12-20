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
            EnumWindows, FindWindowExW, FindWindowW, SW_HIDE, SW_SHOW, ShowWindow,
        },
    },
    core::w,
};

use crate::runtime::{FeatureModule, RuntimeContext};

/// 全局桌面美学与系统增强模块：
/// - 一键隐藏 Windows 原生桌面图标（关闭或进程退出时自动恢复可见性，确保随时可逆）
/// - 按昼夜时段自动切换深浅外观感知
/// - 系统音量/亮度/大小写 OSD 状态联动
pub struct DesktopAestheticsModule {
    icons_hidden_by_lumi: bool,
    auto_day_night: bool,
    last_day_mode: Option<bool>,
    last_day_check: Option<Instant>,
    osd_takeover: bool,
    last_osd_summary: Option<String>,
}

impl Default for DesktopAestheticsModule {
    fn default() -> Self {
        Self {
            icons_hidden_by_lumi: false,
            auto_day_night: false,
            last_day_mode: None,
            last_day_check: None,
            osd_takeover: false,
            last_osd_summary: None,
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
        let want_hide = config.aesthetics.hide_desktop_icons;
        if want_hide && !self.icons_hidden_by_lumi {
            if set_desktop_icons_visible(false) {
                self.icons_hidden_by_lumi = true;
            }
        } else if !want_hide && self.icons_hidden_by_lumi {
            set_desktop_icons_visible(true);
            self.icons_hidden_by_lumi = false;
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

    fn tick_and_render(&mut self, now: Instant, ctx: &mut RuntimeContext<'_>) -> bool {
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

fn set_desktop_icons_visible(visible: bool) -> bool {
    let Some(view) = find_desktop_icon_view() else {
        return false;
    };
    unsafe {
        let _ = ShowWindow(view, if visible { SW_SHOW } else { SW_HIDE });
    }
    true
}
