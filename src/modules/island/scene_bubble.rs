//! 灵动岛气泡托管子模块：负责气泡的发射守卫、悬停/点击/右键/超时交互及独立覆盖层绘制。
use super::*;

impl Scene {
    /// 统一气泡发射入口（供表情时间线、轻量系统反馈及后续新导入事件线直接调用）。
    /// 当 `config.robot_bubbles == false` 时静默返回 `Ok(false)`，零窗口与渲染开销。
    pub(crate) fn emit_bubble(
        &mut self,
        host: HWND,
        config: &Island,
        request: BubbleRequest,
    ) -> WinResult<bool> {
        if !config.robot_bubbles
            || !config.enabled
            || !self.island_allowed
            || !self.visible
            || self.foreground.fullscreen_on(self.monitor)
            || self.state.mode() == IslandMode::Hidden
        {
            return Ok(false);
        }
        if !self.bubble_state.show(request) {
            return Ok(false);
        }
        // 系统反馈或主动互动替换气泡后，右键不应算作拒绝陪伴。
        self.companion.shown(config, None, Instant::now());
        self.arm_bubble_timer(host)?;
        self.draw_bubble_overlay(host, config)?;
        self.sync_frames()?;
        Ok(true)
    }

    /// 轻量系统反馈双轨路由：开启气泡时走无缝话泡（不打断岛内歌词与媒体），关闭时回退至原有岛内 Toast。
    pub(crate) fn show_system_feedback(
        &mut self,
        host: HWND,
        config: &Island,
        title: &str,
        detail: String,
        tone: BubbleTone,
    ) -> WinResult<()> {
        if config.robot_bubbles && self.island_allowed && self.visible {
            let text = if detail.is_empty() {
                title.to_owned()
            } else {
                format!("{title} · {detail}")
            };
            let req = BubbleRequest::system(text)
                .with_tone(tone)
                .with_priority(lumi_island::ReactionPriority::Event);
            if self.emit_bubble(host, config, req)? {
                return Ok(());
            }
        }
        self.show_toast(host, config, title, detail)
    }

    pub(crate) fn on_bubble_hover(
        &mut self,
        host: HWND,
        config: &Island,
        hovered: bool,
    ) -> WinResult<()> {
        if self.bubble_state.set_hovered(hovered) {
            if hovered {
                self.companion.noticed();
                let _ = unsafe { KillTimer(host, BUBBLE_TIMER) };
            } else {
                self.arm_bubble_timer(host)?;
            }
            self.draw_bubble_overlay(host, config)?;
            self.sync_frames()?;
        }
        Ok(())
    }

    pub(crate) fn on_bubble_click(
        &mut self,
        host: HWND,
        config: &Island,
    ) -> WinResult<Option<String>> {
        let copied = self.bubble_state.active_copy_text().map(str::to_owned);
        if self.bubble_state.dismiss(false) {
            self.companion.noticed();
            let _ = unsafe { KillTimer(host, BUBBLE_TIMER) };
            self.draw_bubble_overlay(host, config)?;
            self.sync_frames()?;
        }
        Ok(copied)
    }

    pub(crate) fn on_bubble_rclick(&mut self, host: HWND, config: &Island) -> WinResult<()> {
        if self.bubble_state.dismiss(false) {
            self.companion.dismiss(Instant::now());
            let _ = unsafe { KillTimer(host, BUBBLE_TIMER) };
            self.draw_bubble_overlay(host, config)?;
            self.sync_frames()?;
        }
        Ok(())
    }

    pub(crate) fn on_bubble_timer(&mut self, host: HWND, config: &Island) -> WinResult<()> {
        let _ = unsafe { KillTimer(host, BUBBLE_TIMER) };
        if self.bubble_state.expire_if_due() {
            self.companion.ignored(Instant::now());
            self.draw_bubble_overlay(host, config)?;
            self.sync_frames()?;
        } else {
            // 旧 WM_TIMER 可能在续期后才送达，按当前气泡的剩余时间重新挂载。
            self.arm_bubble_timer(host)?;
        }
        Ok(())
    }

    pub(crate) fn hide_bubble(&mut self, host: Option<HWND>, drop_window: bool) {
        self.bubble_state.dismiss(true);
        if let Some(host) = host {
            let _ = unsafe { KillTimer(host, BUBBLE_TIMER) };
        }
        if drop_window {
            self.bubble_window = None;
        } else if let Some(window) = &mut self.bubble_window {
            window.set_visible(false);
        }
    }

    fn arm_bubble_timer(&self, host: HWND) -> WinResult<()> {
        if let Some(ms) = self.bubble_state.pending_timeout_ms() {
            set_timer(host, BUBBLE_TIMER, ms)?;
        } else {
            let _ = unsafe { KillTimer(host, BUBBLE_TIMER) };
        }
        Ok(())
    }

    pub(super) fn draw_bubble_overlay(&mut self, host: HWND, config: &Island) -> WinResult<()> {
        if !config.robot_bubbles || !self.bubble_state.is_visible() || !self.visible {
            self.hide_bubble(Some(host), !config.robot_bubbles);
            return Ok(());
        }
        let Some(island_hit) = self.bubble_island_hit.or(self.island_bounds) else {
            return Ok(());
        };
        let Some(text) = self.bubble_state.active_text().map(str::to_owned) else {
            self.hide_bubble(Some(host), false);
            return Ok(());
        };
        let dpi = self.dpi();
        let font_size = (config.compact_font_size_f32() + 0.5).clamp(11.5, 14.0);
        let anchor_mode = BubbleAnchorMode::parse(&config.robot_bubble_position);
        let style_mode = BubbleStyleMode::parse(&config.robot_bubble_style);
        let quiet_or_focus = self.timeline_signals.dnd_enabled
            || config.companion_style() == lumi_core::config::RobotCompanionStyle::Quiet;
        let active_style = self.bubble_state.resolve_style(style_mode, quiet_or_focus);
        let plan = plan_bubble_window(
            island_hit,
            self.monitor_bounds(),
            self.state.edge(),
            config.style == "notch" && self.state.edge() == DockEdge::Top,
            active_style,
            anchor_mode,
            dpi,
            &text,
            font_size,
        );
        self.bubble_tail = plan.tail;

        // 眼神轻微看向话泡方向，不覆盖用户当前光标追踪。
        if self.companion_motion.is_none()
            && self.state.hovered_hit.is_none()
            && let Some(gaze) = self.bubble_state.active_gaze(plan.tail)
        {
            self.state.gaze = gaze;
        }

        if self.device.is_none() {
            self.device = Some(Device::new()?);
        }
        if self.bubble_window.is_none() {
            let window = OverlayWindow::new_interactive(host, plan.bounds)?;
            window.capture_excluded(self.exclude_from_capture)?;
            self.bubble_window = Some(window);
        }

        let font_family = (!config.font_family.eq_ignore_ascii_case("auto"))
            .then_some(config.font_family.as_str());
        let light_mode = self.state.light_mode;
        let bubble_state = &self.bubble_state;
        let device = self.device.as_mut().unwrap();
        let window = self.bubble_window.as_mut().unwrap();
        let mut body_dips = None;

        let draw_once = |window: &mut OverlayWindow,
                         device: &Device,
                         body_out: &mut Option<windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F>| {
            window.draw_in_bounds(plan.bounds, dpi, device, |canvas, w, h| {
                *body_out = draw_bubble(
                    canvas,
                    w,
                    h,
                    bubble_state,
                    plan.style,
                    plan.tail,
                    light_mode,
                    font_size,
                    font_family,
                )?;
                Ok(())
            })
        };

        if let Err(error) = draw_once(window, device, &mut body_dips) {
            if !Device::is_loss(error.code()) {
                return Err(error);
            }
            window.release_surface();
            device.recreate_if_lost(error.code())?;
            draw_once(window, device, &mut body_dips)?;
        }

        // 方案 4（空气感隐形弹幕）保持 100% OS 级鼠标点击穿透；其余方案仅在气泡实心区域拦截交互。
        if plan.style == BubbleStyle::AirMist {
            let _ = window.set_mouse_passthrough(true);
            window.set_screen_hit_regions(Vec::new());
        } else {
            let _ = window.set_mouse_passthrough(false);
            if let Some(body) = body_dips {
                let hit = RECT {
                    left: plan.bounds.left + to_pixels(body.left, dpi),
                    top: plan.bounds.top + to_pixels(body.top, dpi),
                    right: plan.bounds.left + to_pixels(body.right, dpi),
                    bottom: plan.bounds.top + to_pixels(body.bottom, dpi),
                };
                window.set_screen_hit_bounds(hit);
            }
        }
        window.set_visible(true);
        if !self.island_topmost {
            window.set_topmost(false)?;
        }
        Ok(())
    }
}
