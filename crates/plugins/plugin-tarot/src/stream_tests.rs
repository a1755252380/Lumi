use super::*;

struct ReadingTestPlatform(Rc<slint::platform::software_renderer::MinimalSoftwareWindow>);

impl slint::platform::Platform for ReadingTestPlatform {
    fn create_window_adapter(
        &self,
    ) -> Result<Rc<dyn slint::platform::WindowAdapter>, slint::platform::PlatformError> {
        Ok(self.0.clone())
    }
}

#[test]
fn failed_reading_can_be_retried_after_confirmation() {
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};

    let adapter = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(ReadingTestPlatform(adapter))).unwrap();
    let w = MainWindow::new().unwrap();
    let mut s = AppState::new(true, "新月");
    s.question = "测试牌阵".into();
    s.drawn_slots.push(DrawnSlot {
        slot_index: 0,
        slot_label: "今日指引",
        card: deck::build_base_deck().remove(0),
        reversed: false,
        flipped: true,
    });
    w.set_ai_enabled(true);
    w.set_ai_available(true);
    let (tx, rx) = mpsc::channel();

    prepare_reading(&w, &mut s);
    assert!(w.get_show_ai_confirm());
    assert!(!w.get_ai_retry_confirm());
    assert!(rx.try_recv().is_err());
    confirm_reading(&w, &mut s, &tx);
    assert!(matches!(rx.try_recv(), Ok(UiToHost::RequestAi { .. })));
    let first = s.reading;
    apply_ai(&w, &mut s, HostToUi::AiDelta(first, "已生成片段".into()));
    apply_ai(
        &w,
        &mut s,
        HostToUi::AiResult(first, Err("模型超时".into())),
    );
    assert_eq!(w.get_ai_error(), "模型超时");
    assert_eq!(w.get_ai_partial(), "已生成片段");
    assert_eq!(w.get_ai_source(), "offline");
    assert!(!s.online);

    // 离线文字仍在展开时也可以重试，取消确认不会发送请求。
    prepare_reading(&w, &mut s);
    assert!(w.get_show_ai_confirm() && w.get_ai_retry_confirm());
    w.set_show_ai_confirm(false);
    confirm_reading(&w, &mut s, &tx);
    assert!(rx.try_recv().is_err());
    assert_eq!(w.get_ai_error(), "模型超时");
    prepare_reading(&w, &mut s);
    confirm_reading(&w, &mut s, &tx);
    assert!(matches!(rx.try_recv(), Ok(UiToHost::RequestAi { .. })));
    assert_ne!(s.reading, first);
    assert!(w.get_ai_error().is_empty() && w.get_ai_partial().is_empty());
    assert_eq!(w.get_ai_source(), "online");
    apply_ai(&w, &mut s, HostToUi::AiDelta(first, "过期片段".into()));
    apply_ai(
        &w,
        &mut s,
        HostToUi::AiResult(first, Err("过期错误".into())),
    );
    assert!(w.get_ai_error().is_empty());
    let current = s.reading;
    apply_ai(
        &w,
        &mut s,
        HostToUi::AiResult(current, Ok("重试成功".into())),
    );
    assert_eq!(w.get_ai_text(), "重试成功");
    assert!(!w.get_ai_streaming());

    enter_setup(&w, &mut s);
    assert!(w.get_ai_error().is_empty() && w.get_ai_source().is_empty());
    s.host_connected = false;
    w.set_ai_available(false);
    w.set_ai_enabled(true);
    prepare_reading(&w, &mut s);
    assert!(!w.get_show_ai_confirm());
    assert_eq!(w.get_ai_source(), "offline");
    assert!(rx.try_recv().is_err());
}

#[test]
#[ignore = "由宿主 tarot_stream_e2e 使用隔离管道启动"]
fn tarot_pipe_child() {
    let name = std::env::var("TAROT_TEST_PIPE").unwrap();
    let pid = std::env::var("TAROT_HOST_PID").unwrap().parse().unwrap();
    let ipc = ipc::bridge(lumi_sdk::Client::connect(&name, pid, "tarot").unwrap());
    let receive = || {
        ipc.rx_from_host
            .recv_timeout(Duration::from_secs(12))
            .unwrap()
    };
    let HostToUi::Init {
        config,
        data_dir: Some(dir),
    } = receive()
    else {
        panic!("未收到快照")
    };
    assert!(config.use_host_ai);
    let w = MainWindow::new().unwrap();
    let mut s = AppState::new(true, "新月");
    s.question = "测试牌阵".into();
    s.drawn_slots.push(DrawnSlot {
        slot_index: 0,
        slot_label: "指引",
        card: deck::build_base_deck().remove(0),
        reversed: false,
        flipped: true,
    });
    request_reading(&w, &mut s, &ipc.tx_to_host);
    let first = receive();
    assert!(matches!(first, HostToUi::AiDelta(..)));
    apply_ai(&w, &mut s, first);
    assert_eq!(w.get_ai_text(), "星语");
    assert!(w.get_ai_streaming());
    // 只有 Slint 已显示第一段，模拟服务才会返回第二段与最终响应。
    std::fs::write(dir.join("first-rendered"), b"ok").unwrap();
    while s.online {
        apply_ai(&w, &mut s, receive());
    }
    assert_eq!(w.get_ai_text(), "星语指引");
    assert!(!w.get_ai_streaming());
    let old = s.reading;
    request_reading(&w, &mut s, &ipc.tx_to_host);
    apply_ai(&w, &mut s, HostToUi::AiResult(old, Ok("过期".into())));
    assert_ne!(w.get_ai_text(), "过期");
    while s.online {
        apply_ai(&w, &mut s, receive());
    }
    assert_eq!(w.get_ai_source(), "offline");
    assert!(!w.get_ai_error().is_empty());
    assert_eq!(w.get_ai_partial(), "未完成片段");
    assert!(!s.ai_full_text.contains("未完成片段"));
    request_reading(&w, &mut s, &ipc.tx_to_host);
    while s.online {
        apply_ai(&w, &mut s, receive());
    }
    assert_eq!(w.get_ai_text(), "兼容结果");
    request_reading(&w, &mut s, &ipc.tx_to_host);
    while s.online {
        apply_ai(&w, &mut s, receive());
    }
    assert!(w.get_ai_error().contains("未获 AI 授权"));
    assert_eq!(w.get_ai_source(), "offline");
    enter_setup(&w, &mut s);
    apply_ai(&w, &mut s, HostToUi::AiDelta(old, "旧牌阵".into()));
    assert!(w.get_ai_text().is_empty());
    assert!(!w.get_ai_visible());
}
