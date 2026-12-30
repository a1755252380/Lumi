//! 灵动岛气泡托管子模块：负责气泡的发射守卫、悬停/点击/右键/超时交互及独立覆盖层绘制。
use super::*;

/// 左键点击气泡后的宿主动作结果。
pub(crate) struct BubbleClickOutcome {
    pub copy_text: Option<String>,
    pub open_chat: bool,
    pub assistant: Option<(u64, u64)>,
}

fn bubble_chat_owner_id(config: &Island) -> String {
    if config.bubble_ai.personas.current().is_some() {
        return config.bubble_ai.personas.active.clone();
    }
    match config.companion_style() {
        lumi_core::config::RobotCompanionStyle::Quiet => "legacy/quiet".into(),
        lumi_core::config::RobotCompanionStyle::Balanced => "legacy/balanced".into(),
        lumi_core::config::RobotCompanionStyle::Playful => "legacy/playful".into(),
    }
}

impl Scene {
    /// 记录当前展示的陪伴气泡元数据，并在开启「气泡融入陪伴聊天」时写入跨进程桥接。
    pub(crate) fn record_companion_bubble(
        &mut self,
        config: &Island,
        intent: &BubbleIntent,
        text: &str,
    ) {
        if intent.is_system_noise() || text.trim().is_empty() {
            self.active_bubble_meta = None;
            return;
        }
        self.active_bubble_meta = Some((intent.clone(), text.to_owned()));
        let prefs = &config.companion_preferences;
        if prefs.chat_sync_enabled {
            let persona_id = bubble_chat_owner_id(config);
            let high_value = intent.is_high_value();
            let hint = intent.event_key().to_owned();
            let text_owned = text.to_owned();
            std::thread::spawn(move || {
                lumi_core::bubble_chat_bridge::publish_bubble(
                    &persona_id,
                    &text_owned,
                    high_value,
                    false,
                    &hint,
                );
            });
        }
    }

    /// 桌面场景感知：会议结束迎回、听歌切歌点评、前台应用大类切换（不读取任何正文）。
    pub(crate) fn poll_scene_awareness(
        &mut self,
        ctx: &TimelineContext,
    ) -> Option<(BubbleIntent, Option<String>, lumi_core::expressions::Expression)> {
        let now = Instant::now();
        // 1. 会议 / 语音结束迎回：麦克风或摄像头开启 >= 90 秒后关闭。
        let in_call = ctx.mic_on || ctx.camera_on;
        if in_call {
            self.meeting_active_since.get_or_insert(now);
        } else if let Some(since) = self.meeting_active_since.take()
            && now.saturating_duration_since(since) >= Duration::from_secs(90) {
                return Some((
                    BubbleIntent::MeetingEnd,
                    Some("刚结束一段语音或视频会议".to_owned()),
                    lumi_core::expressions::Expression::Love,
                ));
            }

        // 2. 听歌切歌陪听：非视频播放中，切换到新歌曲并稳定播放 >= 6 秒。
        if let Some(media) = self.state.media.as_ref().filter(|m| m.is_playing && !m.is_video) {
            let title = media.title.trim();
            if !title.is_empty() {
                if title != self.last_music_title {
                    self.last_music_title = title.to_owned();
                    self.music_title_since = Some(now);
                    self.music_commented = false;
                } else if !self.music_commented
                    && self
                        .music_title_since
                        .is_some_and(|t| now.saturating_duration_since(t) >= Duration::from_secs(6))
                {
                    self.music_commented = true;
                    let short: String = title.chars().take(12).collect();
                    return Some((
                        BubbleIntent::MusicComment,
                        Some(short),
                        lumi_core::expressions::Expression::Happy,
                    ));
                }
            }
        } else {
            self.music_title_since = None;
        }

        // 3. 前台应用大类切换：连续写代码/办公 >= 10 分钟后切到视频/聊天/游戏，或深夜在 IDE 写代码。
        use crate::modules::island::signal_probes::ForegroundActivity;
        let current = self.fg_activity_current;
        if let Some(since) = self.fg_activity_since {
            let stayed = now.saturating_duration_since(since);
            if matches!(current, ForegroundActivity::Video | ForegroundActivity::Game)
                && stayed >= Duration::from_secs(12)
                && stayed < Duration::from_secs(20)
                && ctx.active_streak_secs >= 10 * 60
            {
                return Some((
                    BubbleIntent::SceneSwitch,
                    Some(format!("正在{}", current.label())),
                    lumi_core::expressions::Expression::Smug,
                ));
            }
        }
        None
    }

    /// 主动感知事件（RobotActivity / 场景感知）统一发射入口，复用 L1/L2/L3 与防打扰门控。
    pub(crate) fn emit_proactive_bubble(
        &mut self,
        host: HWND,
        config: &Island,
        ctx: &TimelineContext,
        intent: BubbleIntent,
        detail: Option<String>,
        ambient: bool,
    ) -> WinResult<bool> {
        if !config.robot_bubbles {
            return Ok(false);
        }
        let quiet = config.companion_preferences.fullscreen_mute
            && (ctx.dnd_enabled || ctx.foreground_fullscreen);
        if quiet {
            return Ok(false);
        }
        if ambient
            && self.companion.muted_with_activity(
                config,
                &intent,
                ctx.active_streak_secs,
                ctx.typing_streak_secs,
                Instant::now(),
            )
        {
            return Ok(false);
        }
        let slots = BubbleSlots {
            style: ctx.companion_style,
            local_minute: ctx.local_minute,
            streak_min: Some(ctx.active_streak_secs / 60),
            cpu_pct: Some(ctx.cpu_load_pct),
            fullscreen_min: ctx.last_fullscreen_secs.map(|s| s / 60),
            detail,
        };
        let persona = config.bubble_ai.personas.current();
        let mut l2_pool = self.bubble_ai.pool_source(&config.bubble_ai);
        let pool_ref = l2_pool
            .as_mut()
            .map(|p| p as &mut dyn lumi_island::BubblePoolSource);
        let Some(text) =
            self.bubble_copy
                .decide_with_mood(&intent, &slots, pool_ref, persona, ambient, None)
        else {
            return Ok(false);
        };
        let mut req = BubbleRequest::companion(text);
        if let Some(tone) = self.bubble_copy.pack_tone_for(&intent) {
            req.tone = tone;
        }
        let proactivity = config.companion_preferences.proactivity;
        self.bubble_ai.cancel_pending();
        self.pending_ambient = None;
        let deferred_to_l3 = config.bubble_ai.l3_enabled
            && persona.is_none_or(|p| {
                p.events
                    .get(intent.event_key())
                    .is_none_or(|r| r.lines.is_empty())
            })
            && BubbleAiService::is_l3_whitelisted(&intent, &slots, proactivity)
            && self.bubble_ai.request_l3(
                &config.bubble_ai,
                proactivity,
                &intent,
                &slots,
                req.clone(),
            );
        if deferred_to_l3 {
            self.pending_ambient = Some(intent);
            return Ok(true);
        }
        let req_text = req.text.clone();
        if self.emit_bubble(host, config, req)? {
            self.record_companion_bubble(config, &intent, &req_text);
            if ambient {
                self.companion.shown(config, Some(&intent), Instant::now());
            }
            return Ok(true);
        }
        Ok(false)
    }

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
            || (config.companion_preferences.fullscreen_mute
                && self.foreground.fullscreen_on(self.monitor))
            || self.state.mode() == IslandMode::Hidden
        {
            return Ok(false);
        }
        if !self.bubble_state.show(request) {
            return Ok(false);
        }
        self.assistant_action = None;
        self.active_bubble_meta = None;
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

    pub(crate) fn assistant_feedback(
        &mut self,
        host: HWND,
        config: &Island,
        text: &str,
        target: Option<(u64, u64)>,
    ) -> WinResult<()> {
        if let Some(action) = target {
            let request = BubbleRequest::system("计时结束 · 点击完成")
                .with_priority(lumi_island::ReactionPriority::Event);
            if self.emit_bubble(host, config, request)? {
                self.assistant_action = Some(action);
                return Ok(());
            }
        }
        self.show_system_feedback(host, config, text, "轻语 · 任务与提醒".into(), BubbleTone::Success)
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
    ) -> WinResult<BubbleClickOutcome> {
        let copied = self.bubble_state.active_copy_text().map(str::to_owned);
        let meta = self.active_bubble_meta.take();
        let mut open_chat = false;
        let mut assistant = None;
        if self.bubble_state.dismiss(false) {
            assistant = self.assistant_action.take();
            self.companion.noticed();
            self.companion.clear_temp_mute();
            let _ = unsafe { KillTimer(host, BUBBLE_TIMER) };
            self.draw_bubble_overlay(host, config)?;
            self.sync_frames()?;
            let prefs = &config.companion_preferences;
            if copied.is_none()
                && prefs.chat_sync_enabled
                && prefs.click_to_chat
                && let Some((intent, text)) = meta
                && !intent.is_system_noise()
            {
                let persona_id = bubble_chat_owner_id(config);
                let high_value = intent.is_high_value();
                let hint = intent.event_key().to_owned();
                lumi_core::bubble_chat_bridge::publish_bubble(
                    &persona_id,
                    &text,
                    high_value,
                    true,
                    &hint,
                );
                open_chat = true;
            }
        }
        Ok(BubbleClickOutcome {
            assistant,
            copy_text: copied,
            open_chat,
        })
    }

    pub(crate) fn on_bubble_rclick(&mut self, host: HWND, config: &Island) -> WinResult<()> {
        self.active_bubble_meta = None;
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
            self.active_bubble_meta = None;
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
