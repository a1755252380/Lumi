//! 用隐藏的 Win32 窗口和可控时钟回放输入，不移动真实鼠标或写入用户配置。
use super::*;

#[test]
fn dock_hover_name_follows_pointer_without_moving_icons() {
    let displays = topology();
    let monitor = primary_monitor(&displays).unwrap();
    let mut config = DockBarConfig::default();
    config.containers[0].pin("first.exe".into());
    config.containers[0].pin("second.exe".into());
    let mut bar = DockBar::new(HWND::default(), &config, monitor, DropQueue::default()).unwrap();
    bar.reveal.snap(1.0);
    bar.reveal_requested = true;
    for edge in [
        DockEdge::Top,
        DockEdge::Right,
        DockEdge::Bottom,
        DockEdge::Left,
        DockEdge::Floating,
    ] {
        bar.config.edge = edge;
        bar.rebuild();
        bar.reposition().unwrap();
        bar.config.show_hover_name = false;
        let anchor = bar.layout_transform();
        bar.config.show_hover_name = true;
        let (origin, _) = bar.layout_transform();
        for (old, new) in anchor.0.into_iter().zip(origin) {
            assert!((old - new).abs() < 0.01);
        }
        for index in 0..2 {
            let [x, y] = bar.layout.item_center(0, index);
            bar.hover(Some((x, y)));
            assert_eq!(bar.hover_name_target(), Some((0, index)));
        }
        bar.config.show_hover_name = false;
        assert_eq!(bar.hover_name_target(), None);
        bar.config.show_hover_name = true;
        bar.hover(None);
        assert_eq!(bar.hover_name_target(), None);
    }
}

#[test]
#[ignore = "需要 Direct3D 硬件设备，向隐藏窗口提交 DirectWrite 名称提示"]
fn native_hover_name_render() {
    let displays = topology();
    let monitor = primary_monitor(&displays).unwrap();
    let mut config = DockBarConfig::default();
    config.containers[0].items.push(DockItemConfig::App {
        target: "sample.exe".into(),
        label: "编辑器 Editor — 长名称测试".repeat(3),
    });
    let device = Device::new().unwrap();
    let mut bar = DockBar::new(HWND::default(), &config, monitor, DropQueue::default()).unwrap();
    bar.reveal.snap(1.0);
    bar.reveal_requested = true;
    for edge in [
        DockEdge::Top,
        DockEdge::Right,
        DockEdge::Bottom,
        DockEdge::Left,
        DockEdge::Floating,
    ] {
        bar.config.edge = edge;
        bar.rebuild();
        bar.reposition().unwrap();
        let [x, y] = bar.layout.item_center(0, 0);
        bar.hover(Some((x, y)));
        let target = bar.hover_name_target().unwrap();
        let [x, y] = bar.frame().origin;
        let layout = &bar.layout;
        bar.window
            .draw(&device, |canvas, width, height| {
                let view = crate::container::rect(-x, -y, width - x, height - y);
                canvas.with_translation(x, y, || layout.draw_hover_name(canvas, target, view))
            })
            .unwrap();
    }
}

#[test]
fn widget_release_requires_an_uncancelled_press_on_the_same_item() {
    let displays = topology();
    let monitor = primary_monitor(&displays).unwrap();
    let mut config = DockBarConfig::default();
    config.containers[0].items = vec![DockItemConfig::Widget {
        kind: DockWidgetKind::MiniAudio,
        path: None,
    }];
    let mut bar = DockBar::new(HWND::default(), &config, monitor, DropQueue::default()).unwrap();
    bar.reveal.snap(1.0);
    bar.update_window_bounds().unwrap();
    bar.update_hit_regions(&bar.frame(), bar.window.dpi());
    let item = bar._subclass.state.hit_regions.borrow()[0];
    let client = POINT {
        x: (item.left + item.right) / 2,
        y: (item.top + item.bottom) / 2,
    };
    let hit = Some((0, Some(0)));
    let press = |bar: &mut DockBar| bar.begin_drag(POINT::default(), client, false);
    press(&mut bar);
    assert!(bar.take_widget_click(hit));
    assert!(!bar.take_widget_click(hit));
    press(&mut bar);
    assert!(!bar.take_widget_click(Some((0, Some(1)))));
    press(&mut bar);
    bar.cancel_drag().unwrap();
    assert!(!bar.take_widget_click(hit));
}

#[test]
fn dock_native_gap_hit_test_preserves_drop_area() {
    let displays = topology();
    let monitor = primary_monitor(&displays).unwrap();
    let mut config = DockBarConfig::default();
    config.containers[0].slot_count = Some(5);
    config.containers[0].pin("sample.exe".into());
    let mut bar = DockBar::new(HWND::default(), &config, monitor, DropQueue::default()).unwrap();
    bar.reveal.snap(1.0);
    bar.update_window_bounds().unwrap();
    let hwnd = bar.window.hwnd();
    let hit = |mut point: POINT| {
        // SAFETY: 仅向当前线程的隐藏测试窗口发送命中测试，不移动鼠标或触发点击。
        unsafe {
            assert!(ClientToScreen(hwnd, &mut point).as_bool());
            SendMessageW(hwnd, WM_NCHITTEST, WPARAM(0), pack_point(point)).0
        }
    };
    let dpi = bar.window.dpi();
    bar.update_hit_regions(&bar.frame(), dpi);
    let area = bar._subclass.state.drop_regions.borrow()[0];
    let gap = POINT {
        x: area.right - to_pixels(24.0, dpi),
        y: (area.top + area.bottom) / 2,
    };
    let item = bar._subclass.state.hit_regions.borrow()[0];
    let icon = POINT {
        x: (item.left + item.right) / 2,
        y: (item.top + item.bottom) / 2,
    };
    assert!(in_rect(area, gap));
    assert_eq!(hit(icon), HTCLIENT as isize);
    assert_eq!(hit(gap), HTTRANSPARENT as isize);
    bar.config.click_through_gaps = false;
    bar.update_hit_regions(&bar.frame(), dpi);
    assert_eq!(hit(gap), HTCLIENT as isize);
    bar.finish_exit();
    assert_eq!(hit(icon), HTTRANSPARENT as isize);
    assert!(bar._subclass.state.drop_regions.borrow().is_empty());
}

#[test]
fn dock_replay() {
    let displays = topology();
    let monitor = primary_monitor(&displays).unwrap();
    let mut config = DockBarConfig {
        edge: DockEdge::Floating,
        position: Some([0.0, 0.0]),
        hide_mode: DockHideMode::AlwaysHide,
        auto_hide_speed: DockAutoHideSpeed::Normal,
        edge_hint: true,
        ..Default::default()
    };
    let grid = &mut config.containers[0];
    grid.items.clear();
    grid.material = lumi_core::config::DockMaterial::MultiGrid;
    grid.columns = Some(6);
    grid.rows = 2;
    for i in 0..12 {
        grid.pin(format!("sample{i}.exe"));
    }
    let mut bar = DockBar::new(HWND::default(), &config, monitor, DropQueue::default()).unwrap();
    let desktop = ForegroundWindow::default();
    let mut now = Instant::now();
    let mut sample = |bar: &mut DockBar, active, point, ms| {
        now += Duration::from_millis(ms);
        bar.update_target(active, Some(point), false, false, now);
    };
    let mut wakes = 0;
    let mut false_opens = 0;
    for edge in [
        DockEdge::Top,
        DockEdge::Left,
        DockEdge::Right,
        DockEdge::Bottom,
    ] {
        bar.config.edge = edge;
        bar.reposition().unwrap();
        let area = bar.sensor();
        let hit = POINT {
            x: (area.left + area.right) / 2,
            y: (area.top + area.bottom) / 2,
        };
        let away = POINT {
            x: monitor.area.left - 1,
            y: monitor.area.top - 1,
        };
        for _ in 0..250 {
            sample(&mut bar, desktop, hit, 1);
            let opened = bar.reveal_requested;
            sample(&mut bar, desktop, away, 10);
            sample(&mut bar, desktop, away, 300);
            false_opens += usize::from(opened || bar.reveal_requested);
            sample(&mut bar, desktop, hit, 1);
            sample(&mut bar, desktop, hit, 300);
            wakes += usize::from(bar.reveal_requested);
            bar.step(Duration::from_millis(500));
            sample(&mut bar, desktop, away, 1);
            sample(&mut bar, desktop, away, 300);
            bar.step(Duration::from_secs(1));
            assert!(!bar.shown && !bar.animating());
        }
    }
    bar.config.edge = DockEdge::Floating;
    bar.config.hide_mode = DockHideMode::AutoHide;
    bar.reposition().unwrap();
    assert_eq!(bar.wake_edge(), DockEdge::Top);
    let away = POINT {
        x: bar.bounds.right + 200,
        y: bar.bounds.bottom + 200,
    };
    let mut transitions = 0;
    for gap in [0, 17, 19, 17, 19, 17, 19, 26] {
        let area = RECT {
            top: bar.bounds.bottom + to_pixels(gap as f32, monitor.dpi),
            ..monitor.work
        };
        let active = ForegroundWindow {
            state: ForegroundState::AppOpen,
            visible_bounds: Some(area),
            ..Default::default()
        };
        let before = bar.reveal_requested;
        sample(&mut bar, active, away, 100);
        transitions += usize::from(before != bar.reveal_requested);
    }
    println!("wakes={wakes} false_opens={false_opens} transitions={transitions}");
    assert_eq!((wakes, false_opens), (1000, 0));
    assert_eq!(transitions, 1);
    assert!(bar.reveal_requested);
    let inside = POINT {
        x: bar.bounds.left + 30,
        y: bar.bounds.top + 30,
    };
    let covered = ForegroundWindow {
        state: ForegroundState::AppOpen,
        visible_bounds: Some(monitor.work),
        ..Default::default()
    };
    sample(&mut bar, covered, inside, 1);
    assert!(bar.promoted && bar.reveal_requested);
    sample(&mut bar, covered, away, 1);
    sample(&mut bar, covered, inside, 100);
    assert!(bar.edge_deadline.is_none());
    sample(&mut bar, covered, away, 1);
    sample(&mut bar, covered, away, 300);
    bar.step(Duration::from_secs(1));
    sample(&mut bar, covered, inside, 300);
    assert!(!bar.reveal_requested && bar.hint_placement().is_some());

    // 使用真正的边缘区域重新进入，校验反向时没有跳回起点。
    let sensor = bar.sensor();
    let edge = POINT {
        x: (sensor.left + sensor.right) / 2,
        y: sensor.top,
    };
    for _ in 0..30 {
        sample(&mut bar, covered, edge, 1);
        sample(&mut bar, covered, edge, 300);
        bar.step(Duration::from_millis(80));
        let before = bar.progress();
        sample(&mut bar, covered, away, 1);
        sample(&mut bar, covered, away, 300);
        assert!(!bar.reveal_requested);
        assert_eq!(bar.progress(), before);
        bar.step(Duration::from_millis(50));
        let partial = bar.progress();
        assert!(partial > 0.0 && partial < before);
        sample(&mut bar, covered, edge, 1);
        sample(&mut bar, covered, edge, 300);
        assert_eq!(bar.progress(), partial);
        bar.step(Duration::from_millis(100));
        assert!(bar.progress() > partial);
    }
    bar.reset_edge_reveal();
    bar.reveal.snap(0.0);
    bar.finish_exit();
    bar.suspended = true;
    assert!(bar.hint_placement().is_none() && bar.edge_deadline.is_none());
    bar.suspended = false;
    bar.config.edge_hint = false;
    assert!(bar.hint_placement().is_none());
    sample(&mut bar, covered, edge, 1);
    let sweep = POINT {
        x: edge.x + to_pixels(32.0, monitor.dpi),
        ..edge
    };
    sample(&mut bar, covered, sweep, 100);
    assert!(!bar.promoted);
    sample(&mut bar, covered, sweep, 100);
    assert!(bar.promoted);
}

#[test]
fn compare_avoidance_gaps_at_multiple_dpis() {
    for dpi in [96, 120, 144, 192] {
        let dock = RECT {
            left: -640,
            top: 0,
            right: -200,
            bottom: 180,
        };
        let mut dodging = false;
        for (gap, expected) in [
            (26, false),
            (19, false),
            (17, true),
            (19, true),
            (23, true),
            (24, false),
        ] {
            let window = RECT {
                top: dock.bottom + to_pixels(gap as f32, dpi),
                bottom: 900,
                ..dock
            };
            dodging = approaches_dock(dock, window, dpi, dodging);
            assert_eq!(dodging, expected, "dpi={dpi}, gap={gap}");
        }
    }
}

#[test]
#[ignore = "需要交互式 Windows 桌面，仅输出候选窗口数量和耗时"]
fn compare_window_scans() {
    for monitor in topology() {
        let start = Instant::now();
        let mut candidates = 0;
        for _ in 0..100 {
            candidates += lumi_core::avoidance::visible_windows_on(monitor.area).len();
        }
        let all = start.elapsed();
        let start = Instant::now();
        for _ in 0..100 {
            // SAFETY: 只读取前台窗口句柄，窗口可能已关闭，由查询函数处理。
            let _ = foreground_window(unsafe { GetForegroundWindow() });
        }
        println!(
            "100 scans: candidates={candidates}, all={all:?}, foreground={:?}",
            start.elapsed()
        );
    }
}

#[test]
#[ignore = "短暂显示原生测试栏，测量首帧提交时间"]
fn native_first_frame() {
    let monitors = topology();
    let monitor = primary_monitor(&monitors).unwrap();
    let config = lumi_core::config::Dock::default().bars.remove(0);
    let device = Device::new().unwrap();
    let mut bar = DockBar::new(HWND::default(), &config, monitor, DropQueue::default()).unwrap();
    let frame = Duration::from_secs_f64(1.0 / f64::from(bar.refresh_hz.max(60)));
    let mut samples = Vec::new();
    let widgets = Widgets::default();
    for _ in 0..30 {
        bar.reveal.snap(0.0);
        let start = Instant::now();
        bar.set_revealed(true);
        bar.step(frame);
        bar.draw(&device, false, false, true, 62, "liquid_glass", false, &mut None, &[], &widgets).unwrap();
        samples.push(start.elapsed());
        assert!(bar.progress() > 0.0 && bar.window.hwnd() != HWND::default());
    }
    bar.finish_exit();
    let cold = samples[0];
    samples.sort();
    println!(
        "first submit={cold:?}, P95={:?}, frame={frame:?}",
        samples[28]
    );
}

#[test]
#[ignore = "需要 Windows 消息队列，使用临时配置验证后台保存与撤销"]
fn native_edit_round_trip() {
    let dir = std::env::temp_dir().join(format!(
        "lumi-roundtrip-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("config.toml");
    let mut config = AppConfig::default();
    config.dock.enabled = true;
    let mut source = DockBarConfig::default();
    source.containers[0].items.clear();
    source.containers[0].pin("source.exe".into());
    let mut target = source.clone();
    target.id = "second".into();
    target.show_hover_name = false;
    target.click_through_gaps = false;
    target.edge = if source.edge == DockEdge::Top {
        DockEdge::Bottom
    } else {
        DockEdge::Top
    };
    target.containers[0].items.clear();
    target.containers[0].pin("target.exe".into());
    config.dock.bars = vec![source, target];
    config.save(&path).unwrap();
    let host = OverlayWindow::new(
        HWND::default(),
        RECT {
            left: 0,
            top: 0,
            right: 2,
            bottom: 2,
        },
    )
    .unwrap();
    let mut manager = DockManager::new(host.hwnd());
    manager.configure(&config).unwrap();
    let original = config.dock.bars[0].clone();
    let mut edited = original.clone();
    edited
        .placements
        .push(lumi_core::config::DockPlacement::from(&original));
    edited.icon_size = 64.0;
    let wait_for_save = |manager: &mut DockManager, config: &AppConfig| {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut msg = MSG::default();
        loop {
            // SAFETY: 只读取当前测试窗口的编辑完成消息。
            if unsafe {
                PeekMessageW(
                    &mut msg,
                    host.hwnd(),
                    edits::EDIT_READY,
                    edits::EDIT_READY,
                    PM_REMOVE,
                )
            }
            .as_bool()
            {
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(manager.message(&msg, &path, config).unwrap());
    };
    for expected in [edited, original] {
        let runtime = manager.runtime.as_mut().unwrap();
        let updates = if runtime.undo.is_empty() {
            vec![expected.clone()]
        } else {
            runtime.undo.clone()
        };
        runtime.submit(&path, updates);
        wait_for_save(&mut manager, &config);
        assert_eq!(manager.take_bar_update().unwrap(), expected);
        assert_eq!(manager.runtime.as_ref().unwrap().bars[0].config, expected);
        config = AppConfig::load(&path).unwrap();
        assert_eq!(config.dock.bars[0], expected);
    }
    // 模拟快速跨栏，按下和松手之间没有收到移动消息。
    let runtime = manager.runtime.as_mut().unwrap();
    let center = |bar: &mut DockBar| {
        bar.shown = true;
        bar.reveal_requested = true;
        bar.reveal.snap(1.0);
        bar.update_window_bounds().unwrap();
        let ([left, top], scale) = bar.layout_transform();
        let [x, y] = bar.layout.item_center(0, 0);
        POINT {
            x: (left + x * scale).round() as i32,
            y: (top + y * scale).round() as i32,
        }
    };
    let start = center(&mut runtime.bars[0]);
    let end = center(&mut runtime.bars[1]);
    let hwnd = runtime.bars[0].window.hwnd();
    // 先走捕获丢失路径，确认随后的松手不会提交编辑。
    let before = std::fs::read(AppConfig::dock_bar_path(&path, &config.dock.bars[0].id)).unwrap();
    for (message, point) in [
        (POINTER_DOWN, start),
        (POINTER_DRAG, end),
        (OVERLAY_CAPTURE_LOST, end),
        (POINTER_UP, end),
    ] {
        let msg = MSG {
            message,
            wParam: WPARAM(hwnd.0 as usize),
            lParam: pack_point(point),
            ..Default::default()
        };
        assert!(runtime.handle(&msg, &path, &config).unwrap());
        if message == POINTER_DRAG {
            assert!(
                runtime.bars[0]
                    .drag
                    .as_ref()
                    .is_some_and(|drag| drag.active)
            );
            assert!(runtime.bars[1].external_insertion.is_some());
            assert!(runtime.bars[1].dirty);
        }
        if message == OVERLAY_CAPTURE_LOST {
            assert!(runtime.bars[1].external_insertion.is_none());
        }
    }
    assert!(runtime.pending_edit.is_none() && runtime.bars[0].drag.is_none());
    assert!(runtime.bars[1].external_insertion.is_none());
    assert_eq!(runtime.bars[0].config, config.dock.bars[0]);
    assert_eq!(
        std::fs::read(AppConfig::dock_bar_path(&path, &config.dock.bars[0].id)).unwrap(),
        before
    );
    // 取消后图标从拖放位置回弹，等动画归位再从原中心开始第二次手势。
    for _ in 0..120 {
        runtime.bars[0].step(Duration::from_millis(16));
    }
    assert!(!runtime.bars[0].layout.active());
    let start = center(&mut runtime.bars[0]);
    let end = center(&mut runtime.bars[1]);
    for (message, point) in [(POINTER_DOWN, start), (POINTER_UP, end)] {
        let msg = MSG {
            message,
            wParam: WPARAM(hwnd.0 as usize),
            lParam: pack_point(point),
            ..Default::default()
        };
        assert!(runtime.handle(&msg, &path, &config).unwrap());
    }
    assert!(runtime.pending_edit.is_some());
    assert!(runtime.bars[1].external_insertion.is_none());
    wait_for_save(&mut manager, &config);
    let saved = AppConfig::load(&path).unwrap();
    assert!(saved.dock.bars[0].click_through_gaps);
    assert!(saved.dock.bars[0].show_hover_name);
    assert!(!saved.dock.bars[1].click_through_gaps);
    assert!(!saved.dock.bars[1].show_hover_name);
    assert!(saved.dock.bars[0].containers[0].items.is_empty());
    assert!(
        saved.dock.bars[1].containers[0]
            .items
            .contains(&config.dock.bars[0].containers[0].items[0])
    );
    manager.disable();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "需要 Windows 桌面，循环创建并销毁双栏和后台服务"]
fn native_dock_lifecycle() {
    let host = OverlayWindow::new(
        HWND::default(),
        RECT {
            left: 0,
            top: 0,
            right: 2,
            bottom: 2,
        },
    )
    .unwrap();
    let mut config = AppConfig::default();
    config.dock.enabled = true;
    let mut first = DockBarConfig::default();
    first.containers[0].pin("explorer.exe".into());
    let mut second = first.clone();
    second.id = "secondary".into();
    second.edge = DockEdge::Right;
    second.click_through_gaps = false;
    config.dock.bars = vec![first, second];
    let mut manager = DockManager::new(host.hwnd());
    let displays = topology();
    for cycle in 1..=20 {
        manager.configure(&config).unwrap();
        let runtime = manager.runtime.as_mut().unwrap();
        assert_eq!(runtime.bars.len(), 2);
        assert!(runtime.icons.is_some() && runtime.tracker.is_some());
        let windows: Vec<_> = runtime
            .bars
            .iter_mut()
            .map(|bar| {
                bar.reveal.snap(1.0);
                bar.shown = true;
                bar.reveal_requested = true;
                bar.update_hit_regions(&bar.frame(), bar.window.dpi());
                assert!(!bar._subclass.state.hit_regions.borrow().is_empty());
                bar.finish_exit();
                assert!(!bar.animating());
                assert!(bar._subclass.state.hit_regions.borrow().is_empty());
                bar.window.hwnd()
            })
            .collect();
        manager.disable();
        assert!(manager.runtime.is_none() && manager.frame_handle().is_none());
        for hwnd in windows {
            // 只检查本轮创建的窗口，防止禁用后保留透明命中区。
            assert!(!unsafe { IsWindow(hwnd) }.as_bool());
        }
        assert!(same_display_layout(&displays, &topology()));
        std::thread::sleep(Duration::from_millis(100));
        println!("cycle {cycle} stopped");
    }
}

#[test]
#[ignore = "需要 Direct3D 硬件设备，在隐藏窗口提交七种材质和两种主题"]
fn native_material_matrix() {
    use lumi_core::config::DockMaterial::*;
    let monitors = topology();
    let monitor = primary_monitor(&monitors).unwrap();
    let device = Device::new().unwrap();
    let mut config = DockBarConfig::default();
    config.containers[0].pin("sample.exe".into());
    let mut bar = DockBar::new(HWND::default(), &config, monitor, DropQueue::default()).unwrap();
    bar.reveal.snap(1.0);
    let widgets = Widgets::default();
    for material in [
        Follow,
        Transparent,
        AppleGlass,
        ModularPills,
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
    ] {
        bar.config.containers[0].material = material;
        bar.rebuild();
        bar.reposition().unwrap();
        let [x, y] = bar.layout.item_center(0, 0);
        for light in [false, true] {
            for real_backdrop_blur in [false, true] {
                bar.window
                    .draw(&device, |canvas, _, _| {
                        bar.layout.draw(
                            canvas,
                            &mut DrawData {
                                light,
                                real_backdrop_blur,
                                glass_refraction: true,
                                unified_material: "liquid_glass",
                                glass_intensity: 65,
                                wallpaper: None,
                                reveal_alpha: 1.0,
                                resizing: None,
                                hover: Some((0, Some(0))),
                                dragging: None,
                                hide_drag_preview: false,
                                icons: &mut None,
                                windows: &[],
                                widgets: &widgets,
                            },
                        )
                    })
                    .unwrap();
                assert_eq!(bar.layout.hit(x, y), Some((0, Some(0))));
            }
        }
    }
}

#[test]
fn mixed_dpi_reconnect_keeps_saved_floating_layout() {
    let mut primary = primary_monitor(&topology()).unwrap().clone();
    primary.primary = true;
    primary.physical_displays.clear();
    let mut external = primary.clone();
    external.primary = false;
    external.work = RECT {
        left: -2560,
        top: -300,
        right: 0,
        bottom: 1100,
    };
    external.area = external.work;
    external
        .physical_displays
        .push(lumi_core::display::PhysicalDisplay {
            id: "external".into(),
            name: "secondary".into(),
        });
    let config = DockBarConfig {
        edge: DockEdge::Floating,
        position: Some([250.0, 180.0]),
        fallback_primary: true,
        monitor_device_id: Some("external".into()),
        ..Default::default()
    };
    let place = |displays: &[Monitor]| {
        let screen = choose_monitor(displays, &config).unwrap();
        let rect = place_bar(&config, screen.work, [360.0, 64.0], screen.dpi);
        assert_eq!(intersection(rect, screen.work), Some(rect));
        rect
    };
    for dpi in [96, 120, 144, 192] {
        external.dpi = dpi;
        let before = place(&[primary.clone(), external.clone()]);
        assert_eq!(before.left, external.work.left + to_pixels(250.0, dpi));
        assert_eq!(before.top, external.work.top + to_pixels(180.0, dpi));
        assert_ne!(place(std::slice::from_ref(&primary)), before);
        assert_eq!(place(&[external.clone(), primary.clone()]), before);
    }
}
