//! P5A 桌面组件持续动效与降级基座。
//!
//! 约束：
//! - 所有新增持续动效默认关闭（`user_enabled = false`）。
//! - 当系统开启“减少动画”（`SPI_GETCLIENTAREAANIMATION == 0`）、组件隐藏、全屏暂停或退出编辑模式时，
//!   必须立即降级为静态渲染并停止对应定时器。

#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};

/// 读取 Windows 系统“减少动画”偏好。
///
/// `SPI_GETCLIENTAREAANIMATION` 返回 `0` 表示用户关闭了客户端区域动画效果，此时视为开启减少动画。
pub fn system_prefers_reduced_motion() -> bool {
    #[cfg(windows)]
    {
        let mut enabled: i32 = 1;
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&mut enabled as *mut i32).cast()),
                Default::default(),
            )
        };
        if ok.is_ok() {
            return enabled == 0;
        }
    }
    false
}

/// 单个桌面组件实例在当前帧的动效决策策略。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MotionPolicy {
    /// 用户是否显式开启该组件（或全局）的持续动效（默认 `false`）。
    pub user_enabled: bool,
    /// 系统是否开启减少动画偏好。
    pub system_reduced_motion: bool,
    /// 组件当前是否可见。
    pub visible: bool,
    /// 是否处于全屏应用/游戏暂停状态。
    pub fullscreen_paused: bool,
    /// 是否处于桌面编辑模式。
    pub editor_active: bool,
}

impl Default for MotionPolicy {
    fn default() -> Self {
        Self {
            user_enabled: false,
            system_reduced_motion: false,
            visible: true,
            fullscreen_paused: false,
            editor_active: false,
        }
    }
}

impl MotionPolicy {
    /// 当前是否允许运行持续动效。
    pub const fn allows_motion(&self) -> bool {
        self.user_enabled
            && !self.system_reduced_motion
            && self.visible
            && !self.fullscreen_paused
            && !self.editor_active
    }

    /// 当前是否必须回退为静态渲染。
    pub const fn static_fallback(&self) -> bool {
        !self.allows_motion()
    }
}

/// 组件动效定时器生命周期统一接口。
pub trait MotionLifecycle {
    fn on_visibility_changed(&mut self, visible: bool);
    fn on_fullscreen_pause(&mut self, paused: bool);
    fn on_editor_closed(&mut self);
    fn on_system_motion_pref_changed(&mut self, reduced: bool);
    fn stop_timers(&mut self);
}

/// 默认动效守卫：在隐藏、全屏暂停、退出编辑或系统减少动画时自动停表并回退静态。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MotionGuard {
    pub policy: MotionPolicy,
    pub timers_active: bool,
}

impl MotionGuard {
    pub fn new(user_enabled: bool, system_reduced_motion: bool) -> Self {
        let policy = MotionPolicy {
            user_enabled,
            system_reduced_motion,
            ..MotionPolicy::default()
        };
        Self {
            policy,
            timers_active: false,
        }
    }

    pub fn sync_timers(&mut self) -> bool {
        self.timers_active = self.policy.allows_motion();
        self.timers_active
    }
}

impl MotionLifecycle for MotionGuard {
    fn on_visibility_changed(&mut self, visible: bool) {
        self.policy.visible = visible;
        if !visible {
            self.stop_timers();
        }
    }

    fn on_fullscreen_pause(&mut self, paused: bool) {
        self.policy.fullscreen_paused = paused;
        if paused {
            self.stop_timers();
        }
    }

    fn on_editor_closed(&mut self) {
        self.policy.editor_active = false;
        self.stop_timers();
    }

    fn on_system_motion_pref_changed(&mut self, reduced: bool) {
        self.policy.system_reduced_motion = reduced;
        if reduced {
            self.stop_timers();
        }
    }

    fn stop_timers(&mut self) {
        self.timers_active = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_motion_policy_is_static_and_off() {
        let policy = MotionPolicy::default();
        assert!(!policy.allows_motion());
        assert!(policy.static_fallback());
    }

    #[test]
    fn motion_guard_stops_timers_on_degradation_events() {
        let mut guard = MotionGuard::new(true, false);
        assert!(guard.sync_timers());
        assert!(guard.timers_active);

        guard.on_visibility_changed(false);
        assert!(!guard.timers_active);
        assert!(guard.policy.static_fallback());

        guard.on_visibility_changed(true);
        assert!(guard.sync_timers());
        guard.on_fullscreen_pause(true);
        assert!(!guard.timers_active);

        guard.on_fullscreen_pause(false);
        assert!(guard.sync_timers());
        guard.on_system_motion_pref_changed(true);
        assert!(!guard.timers_active);

        guard.on_system_motion_pref_changed(false);
        assert!(guard.sync_timers());
        guard.on_editor_closed();
        assert!(!guard.timers_active);
    }
}
