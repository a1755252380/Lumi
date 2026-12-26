use super::*;
use std::rc::Rc;

struct Counter(Rc<Cell<usize>>);
impl Backend for Counter {
    fn apply(&mut self, _: TaskbarWindow, _: Style) -> bool {
        self.0.set(self.0.get() + 1);
        true
    }
}

#[test]
#[ignore = "需要已登录的 Explorer 桌面，模拟材质写入和定时消息"]
fn live_startup_stops_on_confirmation_and_bounds_failed_checks() {
    let host = message_window();
    let mut controller = TaskbarController::new(host);
    let writes = Rc::new(Cell::new(0));
    let policy = Policy::new(
        &Taskbar {
            enabled: true,
            smart_scenes: false,
            desktop_mode: "clear".into(),
            use_win11_tap: false,
            ..Default::default()
        },
        true,
    );
    let mut runtime = Runtime::new(host, Box::new(Counter(writes.clone())), policy, false);
    runtime.refresh(false, false);
    assert!(writes.get() > 0);
    runtime.arm_startup_check(0);
    controller.runtime = Some(runtime);
    let tick = MSG {
        hwnd: host,
        message: WM_TIMER,
        wParam: WPARAM(STARTUP_TIMER),
        ..Default::default()
    };
    let before = writes.get();
    assert!(controller.handle_message(&tick));
    assert_eq!(writes.get(), before);
    assert_eq!(controller.runtime.as_ref().unwrap().startup_step, Some(1));

    struct Readback(bool);
    impl Backend for Readback {
        fn matches_style(&self, _: TaskbarWindow, _: Style) -> Option<bool> {
            Some(self.0)
        }
        fn apply(&mut self, _: TaskbarWindow, style: Style) -> bool {
            assert!(!self.0 || style == Style::NATIVE, "已生效时不应重复写入");
            true
        }
    }
    controller.runtime.as_mut().unwrap().backend = Box::new(Readback(true));
    assert!(controller.handle_message(&tick));
    assert_eq!(controller.runtime.as_ref().unwrap().startup_step, None);
    controller.explorer_restarted();
    controller.runtime.as_mut().unwrap().backend = Box::new(Readback(false));
    for step in 0..STARTUP_DELAYS_MS.len() {
        assert_eq!(
            controller.runtime.as_ref().unwrap().startup_step,
            Some(step)
        );
        assert!(controller.handle_message(&tick));
    }
    assert_eq!(controller.runtime.as_ref().unwrap().startup_step, None);
    let before = writes.get();
    controller.handle_message(&tick);
    assert_eq!(writes.get(), before);
    controller.explorer_restarted();
    assert_eq!(controller.runtime.as_ref().unwrap().startup_step, Some(0));
    drop(controller);
    // SAFETY: 仅检查测试窗口的定时器并销毁该窗口。
    unsafe {
        assert!(KillTimer(host, STARTUP_TIMER).is_err());
        DestroyWindow(host).unwrap();
    }
}

#[test]
#[ignore = "短时运行真实消息循环，供外部采样。材质写入由计数器替代"]
fn live_message_loop_sample() {
    let host = message_window();
    let mut controller = TaskbarController::new(host);
    let writes = Rc::new(Cell::new(0));
    let policy = Policy::new(
        &Taskbar {
            enabled: true,
            desktop_mode: "clear".into(),
            maximized_mode: "acrylic".into(),
            use_win11_tap: false,
            ..Default::default()
        },
        true,
    );
    let mut runtime = Runtime::new(
        host,
        Box::new(Counter(writes.clone())),
        policy.clone(),
        false,
    );
    runtime.refresh(false, false);
    controller.runtime = Some(runtime);
    let mut msg = MSG::default();
    const END_SAMPLE: usize = 99;
    // SAFETY: 测试线程只处理自有消息窗口，计时结束后释放窗口及其定时器。
    unsafe {
        assert_ne!(SetTimer(host, END_SAMPLE, 12_000, None), 0);
        loop {
            assert!(GetMessageW(&mut msg, host, 0, 0).0 > 0);
            if msg.message == WM_TIMER && msg.wParam.0 == END_SAMPLE {
                break;
            }
            if !controller.handle_message(&msg) {
                DispatchMessageW(&msg);
            }
        }
        eprintln!("simulated writes={}", writes.get());
        drop(controller);
        KillTimer(host, END_SAMPLE).unwrap();
        DestroyWindow(host).unwrap();
    }
}

fn message_window() -> HWND {
    // SAFETY: 使用测试线程私有的消息窗口，不接管桌面或修改真实任务栏。
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            windows::core::w!("STATIC"),
            windows::core::w!(""),
            WINDOW_STYLE::default(),
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            None,
            None,
            None,
        )
    }
    .unwrap()
}

#[test]
fn minimize_after_location_change_rechecks_smart_scenes_once() {
    let host = message_window();
    let app = message_window();
    let mut controller = TaskbarController::new(host);
    let config = Taskbar {
        enabled: true,
        smart_scenes: true,
        ..Default::default()
    };
    controller.runtime = Some(Runtime::new(
        host,
        Box::new(Counter(Rc::new(Cell::new(0)))),
        Policy::new(&config, true),
        false,
    ));
    // SAFETY: 只模拟测试线程私有窗口的事件，不最小化真实应用。
    unsafe {
        for event in [EVENT_OBJECT_LOCATIONCHANGE, EVENT_SYSTEM_MINIMIZESTART] {
            window_event(
                HWINEVENTHOOK::default(),
                event,
                app,
                OBJID_WINDOW.0,
                0,
                0,
                0,
            );
        }
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, host, WINDOW_CHANGE, WINDOW_CHANGE, PM_REMOVE).as_bool() {
            assert!(controller.handle_message(&msg));
        }
        let runtime = controller.runtime.as_mut().unwrap();
        assert!(runtime.timer);
        assert_eq!(runtime.stop_recovery_timer(), Some(false));
        assert_eq!(runtime.stop_recovery_timer(), None);
        drop(controller);
        DestroyWindow(app).unwrap();
        DestroyWindow(host).unwrap();
    }
}

#[test]
fn desktop_switch_without_hwnd_forces_refresh_and_cleans_up_timers() {
    let host = message_window();
    let mut controller = TaskbarController::new(host);
    let config = Taskbar {
        enabled: true,
        use_win11_tap: false,
        desktop_mode: "clear".into(),
        maximized_mode: "normal".into(),
        ..Default::default()
    };
    // 仅测试消息调度，任何对真实任务栏的写入都会使测试失败。
    struct NoWrites;
    impl Backend for NoWrites {
        fn apply(&mut self, _: TaskbarWindow, _: Style) -> bool {
            panic!("unexpected taskbar write")
        }
    }
    controller.runtime = Some(Runtime::new(
        host,
        Box::new(NoWrites),
        Policy::new(&config, true),
        false,
    ));
    assert!(controller.handle_message(&MSG {
        hwnd: host,
        message: tap_bridge::TAP_RESULT,
        wParam: WPARAM(0),
        ..Default::default()
    }));
    let runtime = controller.runtime.as_mut().unwrap();
    assert!(runtime.timer && !runtime.force);
    runtime.schedule_recovery(false);
    assert_eq!(runtime.recovery_force, Some(false));
    runtime.failures = RECOVERY_LIMIT;
    let mut message = MSG::default();
    // SAFETY: 同线程模拟无 HWND 的系统事件，只取测试窗口的指定消息。
    unsafe {
        window_event(
            HWINEVENTHOOK::default(),
            EVENT_SYSTEM_DESKTOPSWITCH,
            HWND::default(),
            0,
            0,
            0,
            0,
        );
        assert!(
            PeekMessageW(&mut message, host, SHELL_REFRESH, SHELL_REFRESH, PM_REMOVE).as_bool()
        );
    }
    assert!(controller.handle_message(&message));
    let runtime = controller.runtime.as_mut().unwrap();
    runtime.schedule_recovery(false);
    assert!(runtime.force && runtime.timer);
    assert_eq!(runtime.recovery_force, Some(true));
    assert_eq!(runtime.failures, 0);
    drop(controller);
    assert!(NOTIFY.get().is_none());
    // SAFETY: 窗口仍由当前线程持有，已释放的定时器不能再次删除。
    unsafe {
        assert!(KillTimer(host, REFRESH_TIMER).is_err());
        assert!(KillTimer(host, RECOVERY_TIMER).is_err());
        DestroyWindow(host).unwrap();
    }
}

#[test]
#[ignore = "单独运行，使用真实消息窗口与钩子，模拟外观写入"]
fn live_lifecycle_stress() {
    use std::{cell::RefCell, rc::Rc};
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
    struct Recorder(Rc<RefCell<Vec<(HWND, Style)>>>);
    impl Backend for Recorder {
        fn apply(&mut self, window: TaskbarWindow, style: Style) -> bool {
            self.0.borrow_mut().push((window.hwnd, style));
            true
        }
    }
    fn handles() -> u32 {
        let mut count = 0;
        // SAFETY: 仅获取当前测试进程的计数。
        unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut count).unwrap() };
        count
    }
    let host = message_window();
    let bars = state_machine::snapshot(true);
    let first = bars[0].0;
    let config = Taskbar {
        enabled: true,
        use_win11_tap: false,
        desktop_mode: "clear".into(),
        maximized_mode: "acrylic".into(),
        ..Default::default()
    };
    let policy = Policy::new(&config, true);
    let mut samples = Vec::new();
    for cycle in 0..=100 {
        let writes = Rc::new(RefCell::new(Vec::new()));
        let mut runtime = Runtime::new(
            host,
            Box::new(Recorder(writes.clone())),
            policy.clone(),
            false,
        );
        assert_eq!(runtime.hooks.0.len(), 6);
        let mut snapshot: Vec<_> = bars
            .iter()
            .map(|(bar, _)| (*bar, TaskbarContext::Desktop))
            .collect();
        runtime.apply_snapshot(snapshot.clone(), false, false);
        writes.borrow_mut().clear();
        for context in [
            TaskbarContext::Normal,
            TaskbarContext::Maximized,
            TaskbarContext::StartSearch,
            TaskbarContext::Maximized,
            TaskbarContext::Fullscreen,
            TaskbarContext::Desktop,
            TaskbarContext::Normal,
            TaskbarContext::Desktop,
            TaskbarContext::Normal,
            TaskbarContext::Desktop,
        ] {
            snapshot[0].1 = context;
            runtime.apply_snapshot(snapshot.clone(), false, false);
        }
        assert_eq!(
            *writes.borrow(),
            [
                (first.hwnd, Style::new(TaskbarMode::Acrylic, false)),
                (first.hwnd, Style::NATIVE),
                (first.hwnd, Style::new(TaskbarMode::Acrylic, false)),
                (first.hwnd, Style::NATIVE),
                (first.hwnd, Style::new(TaskbarMode::Clear, false)),
            ]
        );
        writes.borrow_mut().clear();
        runtime.schedule(true);
        runtime.schedule_recovery(true);
        drop(runtime);
        assert_eq!(writes.borrow().len(), bars.len());
        assert!(
            writes
                .borrow()
                .iter()
                .all(|(_, style)| *style == Style::NATIVE)
        );
        assert!(NOTIFY.get().is_none());
        // SAFETY: 测试窗口仍然有效，定时器应已释放。
        unsafe {
            assert!(KillTimer(host, REFRESH_TIMER).is_err());
            assert!(KillTimer(host, RECOVERY_TIMER).is_err());
        }
        if cycle % 25 == 0 {
            samples.push(handles());
        }
    }
    // SAFETY: 窗口由本测试线程创建并销毁。
    unsafe { DestroyWindow(host).unwrap() };
    eprintln!("bars={} handles={samples:?}", bars.len());
    assert!(samples[4] <= samples[0] + 2);
}

#[test]
#[ignore = "需要已登录的 Windows Explorer 桌面，只读枚举任务栏"]
fn live_taskbar_snapshot() {
    let bars = state_machine::snapshot(true);
    let fixed = state_machine::snapshot(false);
    assert_eq!(bars.len(), fixed.len());
    assert!(
        fixed
            .iter()
            .all(|(_, context)| *context == TaskbarContext::Desktop)
    );
    for (bar, _) in &bars {
        let monitor = unsafe {
            windows::Win32::Graphics::Gdi::MonitorFromWindow(
                bar.hwnd,
                windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST,
            )
        };
        let info = lumi_core::display::monitor_info(monitor).unwrap();
        let target = info.name.trim_start_matches(r"\\.\");
        let config = Taskbar {
            rules: format!("{target}=blur"),
            ..Default::default()
        };
        let policy = Policy::new(&config, true);
        for (candidate, mode) in policy.modes(&fixed) {
            assert_eq!(
                mode,
                if *bar == candidate {
                    TaskbarMode::Blur
                } else {
                    TaskbarMode::Clear
                }
            );
        }
    }
    assert!(!bars.is_empty());
    let mut tap = tap_bridge::TapBridge::default();
    tap.set_enabled(true);
    let config = Taskbar {
        enabled: true,
        desktop_mode: "normal".into(),
        maximized_mode: "normal".into(),
        ..Default::default()
    };
    assert!(!tap.update(
        HWND::default(),
        &Policy::new(&config, true).modes(&bars),
        false,
        true,
        false
    ));
    assert_eq!(tap.diagnostics(), (true, 0, None, 0));
    let host = message_window();
    let hooks = WindowHooks::new(host);
    for (bar, context) in bars {
        assert!(bar.is_current());
        eprintln!("bar={:?} scene={context:?}", bar.hwnd);
        let mut msg = MSG::default();
        // SAFETY: 用真实句柄模拟回调，仅向测试窗口发消息，不操作 Explorer。
        unsafe {
            window_event(
                HWINEVENTHOOK::default(),
                EVENT_OBJECT_SHOW,
                bar.hwnd,
                OBJID_WINDOW.0,
                0,
                0,
                0,
            );
            assert!(
                PeekMessageW(&mut msg, host, SHELL_REFRESH, SHELL_REFRESH, PM_REMOVE).as_bool()
            );
        }
    }
    drop(hooks);
    // SAFETY: 当前线程创建的测试窗口已经解除钩子。
    unsafe { DestroyWindow(host).unwrap() };
}

#[test]
fn effects_reconfigure_is_incremental_and_stops_cleanly_when_disabled() {
    let host = message_window();
    let mut cfg = Taskbar {
        enabled: true,
        desktop_mode: "normal".into(),
        maximized_mode: "normal".into(),
        info_widget_enabled: true,
        info_widget_refresh_ms: 1500,
        ..Default::default()
    };
    let mut effects = effects::Effects::start(host, &cfg, true, false).unwrap();
    assert!(effects.has_worker());
    assert!(effects.has_timer());
    // 微调不透明度与采样间隔应原地更新，不销毁重建实例或重启定时器。
    cfg.tint_opacity = 65;
    cfg.info_widget_refresh_ms = 2000;
    effects.reconfigure(&cfg, true, true);
    assert!(effects.has_worker());
    assert!(effects.has_timer());
    // 关闭信息组件并仅保留原生模式后，工作线程与定时器均应释放。
    cfg.info_widget_enabled = false;
    effects.reconfigure(&cfg, true, false);
    assert!(!effects.has_worker());
    assert!(!effects.has_timer());
    drop(effects);
    unsafe {
        assert!(KillTimer(host, 44).is_err());
        DestroyWindow(host).unwrap();
    }
}
