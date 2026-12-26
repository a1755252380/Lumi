use super::*;
use windows::Win32::{
    Foundation::WAIT_OBJECT_0,
    System::Threading::WaitForSingleObject,
    UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW},
};

fn setup() -> (Scene, Island, POINT) {
    let config = Island {
        edge: "top".into(),
        monitor: "primary".into(),
        show_idle: true,
        ..Default::default()
    };
    let events = EventSink::new(0);
    let mut scene = Scene::new(HWND::default(), &config, events);
    let m = scene.monitor_bounds();
    let origin = POINT {
        x: (m.left + m.right) / 2,
        y: m.top + 10,
    };
    scene.drag = Some(Drag {
        origin,
        grab_offset: POINT::default(),
        active: false,
        floating: None,
        last_center: (origin.x as f32, origin.y as f32),
        velocity_dips: (0., 0.),
        hit_wall: 0,
        painted: None,
    });
    (scene, config, origin)
}

#[test]
fn edge_drag_tracks_reversals_and_releases_with_inertia() {
    let (mut scene, config, origin) = setup();
    let dt = Duration::from_millis(8);
    for offset in [80, -80, -120] {
        let cursor = POINT {
            x: origin.x + offset,
            ..origin
        };
        let drag = scene.drag.take().unwrap();
        assert!(scene.drag_sample(drag, cursor, true, dt, &config));
        scene.state.advance(dt);
        let (x, _) = scene
            .state
            .anchor_center_pixels(scene.monitor_bounds(), scene.dpi());
        assert!(x.abs_diff(cursor.x) <= 1);
    }
    let anchor = scene.state.edge_anchor();
    let drag = scene.drag.take().unwrap();
    scene.drag_sample(
        drag,
        POINT {
            x: origin.x - 120,
            ..origin
        },
        false,
        dt,
        &config,
    );
    assert!(scene.drag.is_none());
    scene.state.advance(dt);
    assert!(scene.state.edge_anchor() < anchor);
    for _ in 0..480 {
        scene.state.advance(dt);
    }
    assert!(!scene.state.is_jelly_active());
}

// 独立原生窗口回放输入，不移动系统光标或修改用户配置。
#[test]
#[ignore = "需要 Windows 桌面和 D3D11，会短暂显示测试岛"]
fn profile_drag() -> WinResult<()> {
    let (mut scene, config, origin) = setup();
    let host = HWND::default();
    let force_redraw = std::env::var_os("LUMI_TEST_FORCE_REDRAW").is_some();
    let monitor = scene.monitor_bounds();
    let hz = monitor_refresh_hz(scene.monitor).clamp(60, 240);
    let span = ((monitor.right - monitor.left) / 4).min(480);
    let rect = scene.state.surface_bounds(monitor, scene.dpi());
    scene.device = Some(Device::new()?);
    scene.window = Some(OverlayWindow::new(host, rect)?);
    scene.draw(host, &config)?;
    let mut timer = FrameTimer::new(hz, Instant::now())?;
    let mut last = Instant::now();
    for phase in ["warmup", "steady", "reverse", "hold"] {
        let mut costs = Vec::new();
        let mut intervals = Vec::new();
        let mut reused = 0;
        let mut worst_error = 0;
        for i in 1..=hz {
            // SAFETY: 定时器由当前测试持有，只派发本线程的窗口消息。
            unsafe {
                assert_eq!(WaitForSingleObject(timer.handle(), 1000), WAIT_OBJECT_0);
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = DispatchMessageW(&msg);
                }
            }
            let now = Instant::now();
            let dt = now - last;
            last = now;
            timer.schedule_next(now)?;
            let t = i as f32 / hz as f32;
            let ratio = match phase {
                "warmup" => -t,
                "steady" => 2. * t - 1.,
                "reverse" => (t * std::f32::consts::TAU * 2.).cos(),
                _ => 1.,
            };
            let cursor = POINT {
                x: origin.x + (ratio * span as f32).round() as i32,
                ..origin
            };
            let drag = scene.drag.take().unwrap();
            let moved = scene.drag_sample(drag, cursor, true, dt, &config);
            let lyric = scene.state.sync_lyric_transition(&config);
            let presentation = scene.state.advance_presentation(dt);
            scene.advance_gaze(dt);
            let changed = scene.state.advance(dt) || lyric || presentation;
            let position_only = !force_redraw && moved && !changed;
            reused += usize::from(scene.draw_frame(host, &config, position_only)?);
            costs.push(now.elapsed().as_micros());
            intervals.push(dt.as_micros());
            let hit = scene.bubble_island_hit.unwrap();
            worst_error = worst_error.max(((hit.left + hit.right) / 2).abs_diff(cursor.x));
        }
        costs.sort_unstable();
        intervals.sort_unstable();
        let p = |values: &[u128], q: usize| values[(values.len() * q).div_ceil(100) - 1];
        let late = intervals
            .iter()
            .filter(|&&us| us > 1_500_000 / hz as u128)
            .count();
        println!(
            "{phase} {hz}Hz dpi={} reuse={reused}/{hz} work_us p50/p95/p99={}/{}/{} interval_us p95/p99={}/{} late={late} max_error_px={worst_error}",
            scene.dpi(),
            p(&costs, 50),
            p(&costs, 95),
            p(&costs, 99),
            p(&intervals, 95),
            p(&intervals, 99)
        );
        if phase != "warmup" {
            assert!(worst_error <= 1);
        }
    }
    // 不推进动画，只改变位置，验证复用路径同时移动命中区。
    let before = scene.bubble_island_hit.unwrap();
    let drag = scene.drag.take().unwrap();
    let cursor = POINT {
        x: origin.x + span - 20,
        ..origin
    };
    scene.drag_sample(drag, cursor, true, frame_interval(hz), &config);
    assert!(scene.draw_frame(host, &config, true)?);
    let after = scene.bubble_island_hit.unwrap();
    assert_eq!(before.left - after.left, 20);
    assert!(!scene.draw_frame(host, &config, false)?);
    Ok(())
}

#[test]
fn drag_defers_desktop_spectrum_redraw_and_tracks_pending() {
    let (mut scene, island, _origin) = setup();
    let mut config = AppConfig {
        island,
        ..Default::default()
    };
    config.visualizer.enabled = true;
    config.visualizer.style = "mirror_lake".into();
    let spectrum = DesktopSpectrum::default();
    let now = Instant::now();
    assert!(spectrum.audio_frame_due(now, false));
    assert!(spectrum.audio_frame_due(now, true));
    assert!(!spectrum.has_pending_audio_redraw());

    scene.spectrum = Some(spectrum);
    assert!(scene.is_dragging());
    let bars = [0.42; 64];
    scene.update_spectrum(HWND::default(), &config, bars).unwrap();
    let spectrum = scene.spectrum.as_ref().unwrap();
    assert!(spectrum.has_pending_audio_redraw());
    assert!(spectrum.window.is_none(), "拖动期间不应在 update_spectrum 中直接创建或重绘桌面频谱");
}

// 完整复现灵动岛拖动 + 镜湖桌面频谱同线程调度（含 60 Hz 音频更新与预算内补绘）。
#[test]
#[ignore = "需要 Windows 桌面和 D3D11，会短暂显示测试岛与桌面频谱"]
fn profile_drag_with_mirror_lake() -> WinResult<()> {
    let (mut scene, island, origin) = setup();
    let host = HWND::default();
    let mut config = AppConfig {
        island,
        ..Default::default()
    };
    config.visualizer.enabled = true;
    config.visualizer.style = "mirror_lake".into();
    config.visualizer.topmost = false;

    let monitor = scene.monitor_bounds();
    let hz = monitor_refresh_hz(scene.monitor).clamp(60, 240);
    let span = ((monitor.right - monitor.left) / 4).min(380);
    let rect = scene.state.surface_bounds(monitor, scene.dpi());
    scene.device = Some(Device::new()?);
    scene.window = Some(OverlayWindow::new(host, rect)?);
    scene.visible = true;
    scene.spectrum_monitor = scene.monitor;
    scene.spectrum_allowed = true;
    scene.spectrum = Some(DesktopSpectrum::default());
    scene.draw(host, &config.island)?;

    // 预热两帧镜湖频谱：首帧建窗，次帧建立稳态绘制耗时基线。
    let warmup_bars = std::array::from_fn(|i| ((i * 11) % 64) as f32 / 64.0);
    for _ in 0..2 {
        if let Some(spectrum) = &mut scene.spectrum {
            spectrum.state.update_bars(warmup_bars, 1.0 / 60.0);
            spectrum
                .state
                .update_borderless(&warmup_bars, 1.0 / 60.0, &config.visualizer);
        }
        scene.redraw_spectrum(host, &config);
    }
    let est_us = scene
        .spectrum
        .as_ref()
        .map_or(0, |s| s.estimated_draw_cost().as_micros());
    println!("mirror_lake warmup steady_est_us={est_us}");

    scene.running_frames = Some(FrameTimer::new(hz, Instant::now())?);
    let mut last = Instant::now();
    let mut next_audio = last;
    let audio_step = Duration::from_nanos(1_000_000_000 / 60);
    let total_frames = hz * 3;
    let mut intervals = Vec::with_capacity(total_frames as usize);
    let mut island_costs = Vec::with_capacity(total_frames as usize);
    let mut spectrum_costs = Vec::new();
    let mut audio_events = 0usize;

    for i in 1..=total_frames {
        let handle = scene.running_frames.as_ref().unwrap().handle();
        unsafe {
            assert_eq!(WaitForSingleObject(handle, 1000), WAIT_OBJECT_0);
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = DispatchMessageW(&msg);
            }
        }
        let now = Instant::now();
        let dt = now - last;
        last = now;
        scene.running_frames.as_mut().unwrap().schedule_next(now)?;

        // 模拟 60 Hz 音频回环事件到达并合并到桌面频谱状态。
        while next_audio <= now {
            next_audio += audio_step;
            audio_events += 1;
            let phase = audio_events as f32 * 0.15;
            let bars = std::array::from_fn(|b| {
                (0.25 + 0.65 * ((phase + b as f32 * 0.19).sin() * 0.5 + 0.5)).clamp(0.0, 1.0)
            });
            scene.update_spectrum(host, &config, bars)?;
        }

        let t = i as f32 / hz as f32;
        let ratio = (t * std::f32::consts::TAU * 1.5).sin();
        let cursor = POINT {
            x: origin.x + (ratio * span as f32).round() as i32,
            ..origin
        };
        let drag = scene.drag.take().unwrap();
        let moved = scene.drag_sample(drag, cursor, true, dt, &config.island);
        let presentation = scene.state.advance_presentation(dt);
        scene.advance_gaze(dt);
        let changed = scene.state.advance(dt) || presentation;
        let position_only = moved && !changed;
        let _ = scene.draw_frame(host, &config.island, position_only)?;
        let island_us = now.elapsed().as_micros();

        let before_spec = Instant::now();
        let had_pending = scene
            .spectrum
            .as_ref()
            .is_some_and(DesktopSpectrum::has_pending_audio_redraw);
        scene.flush_deferred_spectrum(host, &config);
        let drew_spec = had_pending
            && !scene
                .spectrum
                .as_ref()
                .is_some_and(DesktopSpectrum::has_pending_audio_redraw);
        if drew_spec {
            spectrum_costs.push(before_spec.elapsed().as_micros());
        }

        if i > hz / 2 {
            intervals.push(dt.as_micros());
            island_costs.push(island_us);
        }
    }

    intervals.sort_unstable();
    island_costs.sort_unstable();
    spectrum_costs.sort_unstable();
    let p = |values: &[u128], q: usize| {
        if values.is_empty() {
            0
        } else {
            values[(values.len() * q).div_ceil(100) - 1]
        }
    };
    let late_threshold = 1_500_000 / hz as u128;
    let late = intervals.iter().filter(|&&us| us > late_threshold).count();
    let late_pct = late as f64 * 100.0 / intervals.len().max(1) as f64;
    println!(
        "mirror_lake_drag {hz}Hz frames={} audio_events={audio_events} spec_draws={} \
         interval_us p50/p95/p99={}/{}/{} late={late} ({late_pct:.2}%) \
         island_us p50/p99={}/{} spec_us p50/p95/p99={}/{}/{}",
        intervals.len(),
        spectrum_costs.len(),
        p(&intervals, 50),
        p(&intervals, 95),
        p(&intervals, 99),
        p(&island_costs, 50),
        p(&island_costs, 99),
        p(&spectrum_costs, 50),
        p(&spectrum_costs, 95),
        p(&spectrum_costs, 99),
    );
    Ok(())
}
