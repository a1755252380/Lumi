// 使用真实任务栏页面，拦截业务回调，测试不读写用户配置和 Windows 设置。
use super::tests::test_settings_window;
use super::*;
use slint::platform::{Key, PointerEventButton, WindowEvent};

#[test]
fn taskbar_confirmation_traps_focus_and_restores_trigger() {
    let window = test_settings_window();
    let ui = SettingsCenter::new().unwrap();
    ui.global::<Theme>().set_anim_duration(0);
    let settings = ui.global::<Settings>();
    let state = State {
        file: ConfigFile::new(AppConfig::default()),
        page: 3,
        dock: None,
        outputs: vec![],
        inputs: vec![],
        wireless_devices: vec![],
        devices_filter: 0,
    };
    settings.set_page(3);
    settings.set_fields(model(
        TABS[3].rows.iter().map(|row| state.field(row)).collect(),
    ));
    let calls = Rc::new(RefCell::new(Vec::<String>::new()));
    let log = calls.clone();
    settings.on_change_theme(move |_| log.borrow_mut().push("theme".into()));
    let log = calls.clone();
    settings.on_action(move |name| log.borrow_mut().push(name.to_string()));
    let log = calls.clone();
    settings.on_reset_taskbar_section(move |i| log.borrow_mut().push(format!("reset-{i}")));
    ui.show().unwrap();
    ui.window()
        .dispatch_event(WindowEvent::WindowActiveChanged(true));
    for (width, height, x, y) in [(860, 610, 761., 345.), (1420, 860, 1340., 345.)] {
        window.set_size(slint::PhysicalSize::new(width, height));
        let frame = || {
            slint::platform::update_timers_and_animations();
            let mut buffer = vec![slint::Rgb8Pixel::default(); (width * height) as usize];
            ui.window().request_redraw();
            window.draw_if_needed(|r| {
                r.render(&mut buffer, width as usize);
            });
            buffer
        };
        // 排除右侧自动淡出的滚动条，只比较弹窗所在区域。
        let same = |a: &[slint::Rgb8Pixel], b: &[slint::Rgb8Pixel]| {
            a.chunks_exact(width as usize)
                .zip(b.chunks_exact(width as usize))
                .all(|(a, b)| a[..a.len() - 16] == b[..b.len() - 16])
        };
        let press = |key: Key| {
            ui.window()
                .dispatch_event(WindowEvent::KeyPressed { text: key.into() });
            ui.window()
                .dispatch_event(WindowEvent::KeyReleased { text: key.into() });
            slint::platform::update_timers_and_animations();
        };
        let click = |x, y| {
            let position = slint::LogicalPosition::new(x, y);
            let button = PointerEventButton::Left;
            ui.window()
                .dispatch_event(WindowEvent::PointerMoved { position });
            ui.window()
                .dispatch_event(WindowEvent::PointerPressed { position, button });
            ui.window()
                .dispatch_event(WindowEvent::PointerReleased { position, button });
            ui.window().dispatch_event(WindowEvent::PointerExited);
            slint::platform::update_timers_and_animations();
        };
        frame();
        click(x, y);
        assert_eq!(settings.get_confirm_command(), "reset-taskbar-section");
        let opened = frame();
        super::tests::capture_persona_frame("focus-open", width, height, &opened);
        for key in [Key::Tab, Key::Backtab] {
            for _ in 0..4 {
                press(key);
            }
        }
        let wrapped = frame();
        super::tests::capture_persona_frame("focus-wrapped", width, height, &wrapped);
        press(Key::Return);
        assert!(calls.borrow().is_empty(), "背景误触 {:?}", calls.borrow());
        assert_eq!(settings.get_confirm_command(), "");
        assert!(same(&opened, &wrapped));
        super::tests::capture_persona_frame("focus-return", width, height, &frame());
        press(Key::Return);
        assert_eq!(settings.get_confirm_command(), "reset-taskbar-section");
        press(Key::Backtab);
        press(Key::Backtab);
        press(Key::Escape);
        frame();
        press(Key::Return);
        assert_eq!(settings.get_confirm_command(), "reset-taskbar-section");
        press(Key::Backtab);
        press(Key::Return);
        assert_eq!(*calls.borrow(), ["reset-0"]);
        calls.borrow_mut().clear();
        frame();
        press(Key::Return);
        assert_eq!(settings.get_confirm_command(), "reset-taskbar-section");
        press(Key::Escape);
        frame();

        settings.set_taskbar_rules(model(vec![crate::TaskbarRule {
            target: "code.exe".into(),
            mode: 1,
        }]));
        frame();
        if width == 860 {
            click(669., 26.);
        } else {
            click(1210., 26.);
        }
        assert_eq!(settings.get_confirm_command(), "reset-page");
        let parent = frame();
        press(Key::Backtab);
        press(Key::Backtab);
        let details = frame();
        press(Key::Return);
        let child = frame();
        super::tests::capture_persona_frame("focus-rules", width, height, &child);
        assert!(child != parent && child != details);
        press(Key::Escape);
        assert_eq!(settings.get_confirm_command(), "reset-page");
        assert!(same(&frame(), &details));
        press(Key::Return);
        assert!(same(&frame(), &child));
        press(Key::Escape);
        press(Key::Escape);
        frame();
        assert_eq!(settings.get_confirm_command(), "");
        press(Key::Return);
        assert_eq!(settings.get_confirm_command(), "reset-page");
        press(Key::Escape);
        assert!(calls.borrow().is_empty());
        frame();
        if width == 1420 {
            let rule = |target: &str| crate::TaskbarRule {
                target: target.into(),
                mode: 1,
            };
            settings.set_taskbar_rules(model(vec![rule("code.exe"), rule("other.exe")]));
            let weak = ui.as_weak();
            let log = calls.clone();
            settings.on_taskbar_rule(move |target, mode| {
                log.borrow_mut().push(format!("{target}/{mode}"));
                let ui = weak.unwrap();
                let settings = ui.global::<Settings>();
                let rows = settings
                    .get_taskbar_rules()
                    .iter()
                    .filter(|r| r.target != target)
                    .collect();
                settings.set_taskbar_rules(model(rows));
                true
            });
            window.set_size(slint::PhysicalSize::new(width, 1500));
            let mut buffer = vec![slint::Rgb8Pixel::default(); width as usize * 1500];
            let mut draw = || {
                slint::platform::update_timers_and_animations();
                ui.window().request_redraw();
                window.draw_if_needed(|r| {
                    r.render(&mut buffer, width as usize);
                });
                super::tests::capture_persona_frame("focus-list", width, 1500, &buffer);
            };
            draw();
            click(1350., 1150.);
            for target in ["code.exe", "other.exe"] {
                assert_eq!(settings.get_confirm_target(), target);
                press(Key::Tab);
                press(Key::Return);
                draw();
                press(Key::Return);
            }
            assert_eq!(*calls.borrow(), ["code.exe/-1", "other.exe/-1", "/0"]);
        }
    }
}
