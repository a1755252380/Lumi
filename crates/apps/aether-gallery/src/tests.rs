use super::*;
use slint::platform::{
    self, Key, PointerEventButton, WindowEvent,
    software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
};
use std::{cell::Cell, rc::Rc, time::Duration};

struct TestPlatform(Rc<MinimalSoftwareWindow>, Rc<Cell<u64>>);
impl platform::Platform for TestPlatform {
    fn duration_since_start(&self) -> Duration {
        Duration::from_millis(self.1.get())
    }
    fn create_window_adapter(
        &self,
    ) -> Result<Rc<dyn platform::WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

// 保留滑入动画。关闭按钮在首帧位于窗口外，外层裁切会让首次 Esc 失效。
#[test]
fn drawer_and_loading_masks_isolate_input() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let clock = Rc::new(Cell::new(0));
    platform::set_platform(Box::new(TestPlatform(window.clone(), clock.clone()))).unwrap();
    let ui = Gallery::new().unwrap();
    ui.on_normalize_name(|name| name.trim().into());
    ui.show().unwrap();
    window.set_size(slint::PhysicalSize::new(960, 680));
    let dispatch = |event| ui.window().dispatch_event(event);
    dispatch(WindowEvent::WindowActiveChanged(true));
    let frame = || {
        platform::update_timers_and_animations();
        ui.window().request_redraw();
        let mut pixels = vec![slint::Rgb8Pixel::default(); 960 * 680];
        window.draw_if_needed(|r| {
            r.render(&mut pixels, 960);
        });
        pixels
    };
    let press = |key: Key| {
        dispatch(WindowEvent::KeyPressed { text: key.into() });
        dispatch(WindowEvent::KeyReleased { text: key.into() });
        frame();
    };
    let click = |x, y| {
        let position = slint::LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        dispatch(WindowEvent::PointerMoved { position });
        dispatch(WindowEvent::PointerPressed { position, button });
        dispatch(WindowEvent::PointerReleased { position, button });
        dispatch(WindowEvent::PointerExited);
        frame();
    };
    frame();
    click(800., 186.);
    assert!(ui.get_drawer());
    press(Key::Escape);
    assert!(!ui.get_drawer());
    press(Key::Return);
    assert!(ui.get_drawer());
    press(Key::Escape);
    assert!(!ui.get_drawer());

    clock.set(500);
    frame();
    click(800., 378.);
    assert!(ui.get_reading());
    clock.set(820);
    frame();
    click(817., 48.);
    assert!(!ui.get_dark());
    press(Key::Tab);
    press(Key::Tab);
    press(Key::Escape);
    assert!(!ui.get_reading());
    press(Key::Return);
    assert!(ui.get_reading());
    press(Key::Escape);
    clock.set(1200);
    frame();
    click(882., 378.);
    assert!(ui.get_writing());
    press(Key::Escape);
    assert!(ui.get_writing());
    ui.set_writing(false);
    clock.set(1600);
    frame();
    click(370., 100.);
    clock.set(2000);
    frame();
    click(885., 405.);
    assert!(ui.get_local_busy());
    clock.set(2350);
    let first = frame();
    // 只比较卡片中部，确保渲染后端真实绘制了变化的方块。
    clock.set(2670);
    let second = frame();
    assert!(
        (350..442)
            .any(|y| first[y * 960 + 535..y * 960 + 645] != second[y * 960 + 535..y * 960 + 645])
    );
    click(885., 405.);
    click(817., 48.);
    assert!(ui.get_dark() && ui.get_local_busy());
    clock.set(4450);
    frame();
    assert!(!ui.get_local_busy());
}
