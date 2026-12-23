use super::*;
use slint::platform::{
    set_platform,
    software_renderer::{MinimalSoftwareWindow, RepaintBufferType, Rgb565Pixel},
    Platform, PlatformError, PointerEventButton, WindowAdapter, WindowEvent,
};

struct LayoutPlatform(Rc<MinimalSoftwareWindow>);

impl Platform for LayoutPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

#[test]
fn choice_cards_reflow_and_flight_targets_follow_the_window() {
    let adapter = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    set_platform(Box::new(LayoutPlatform(adapter.clone()))).unwrap();
    let win = MainWindow::new().unwrap();
    win.set_enable_dust(false);
    win.set_spread_count(5);
    win.set_spread_key("choice".into());
    win.set_stage("reveal".into());
    win.set_slot_cards(ModelRc::new(VecModel::from(vec![
        SlotCardItem::default();
        5
    ])));
    win.show().unwrap();

    // 使用离屏渲染触发布局，验证窄窗换行和宽窗单行时的飞牌坐标。
    for (width, expected_rows) in [(800, 2), (1200, 1), (1600, 1)] {
        win.window().set_size(slint::PhysicalSize::new(width, 760));
        win.window().request_redraw();
        adapter.draw_if_needed(|renderer| {
            let mut pixels = vec![Rgb565Pixel::default(); width as usize * 760];
            renderer.render(&mut pixels, width as usize);
        });
        slint::platform::update_timers_and_animations();
        assert_eq!(win.get_slot_row_count(), expected_rows, "width {width}");
        assert!((1.0..=280.0).contains(&win.get_slot_target_width()));
    }

    let mut state = AppState::new(false, "新月");
    state.spread = SpreadKind::Choice;
    state.stage = "draw";
    win.set_stage("draw".into());
    win.set_row0_cards(ModelRc::from(state.row_models[0].clone()));
    win.set_row1_cards(ModelRc::from(state.row_models[1].clone()));
    win.set_row2_cards(ModelRc::from(state.row_models[2].clone()));
    let target = Rc::new(RefCell::new(None));
    let captured = target.clone();
    win.on_click_table_card(move |_, x, y, tx, ty, width| {
        *captured.borrow_mut() = Some((x, y, tx, ty, width));
    });
    // 点击牌桌上的牌，检查传给飞牌动画的坐标随窗口和牌位变化。
    for (width, wraps) in [(800, true), (1200, false), (1600, false)] {
        win.window().set_size(slint::PhysicalSize::new(width, 760));
        state.table_width = width as f32 - 84.0;
        step_and_sync_table_rows_ui(&win, &mut state);
        win.window().request_redraw();
        adapter.draw_if_needed(|renderer| {
            renderer.render(
                &mut vec![Rgb565Pixel::default(); width as usize * 760],
                width as usize,
            );
        });
        let mut targets = Vec::new();
        for index in [0, 4] {
            win.set_next_slot_index(index);
            *target.borrow_mut() = None;
            'scan: for x in ((width as i32 / 2 - 20)..(width as i32 / 2 + 40)).step_by(10) {
                for y in (190..340).step_by(10) {
                    let position = slint::LogicalPosition::new(x as f32, y as f32);
                    win.window()
                        .dispatch_event(WindowEvent::PointerMoved { position });
                    win.window().dispatch_event(WindowEvent::PointerPressed {
                        position,
                        button: PointerEventButton::Left,
                    });
                    slint::platform::update_timers_and_animations();
                    win.window().dispatch_event(WindowEvent::PointerReleased {
                        position,
                        button: PointerEventButton::Left,
                    });
                    if target.borrow().is_some() {
                        break 'scan;
                    }
                }
            }
            let (x, y, tx, ty, card_width) = target.borrow().expect("牌桌点击应产生飞牌坐标");
            assert!(
                x > 0.0 && y > 0.0 && tx > 0.0 && ty > y && tx + card_width < width as f32,
                "{width}: {x}, {y} -> {tx}, {ty}, {card_width}"
            );
            targets.push((tx, ty));
        }
        assert_eq!(
            (targets[1].1 - targets[0].1).abs() > 1.0,
            wraps,
            "{width}: {targets:?}"
        );
    }
}
