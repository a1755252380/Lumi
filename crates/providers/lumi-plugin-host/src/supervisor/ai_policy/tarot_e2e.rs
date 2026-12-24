//! 由星语脚本在独立测试进程执行，使用真实 SDK 管道、宿主 AI 工作线程和本地 SSE 服务。
use super::*;
use lumi_sdk::{
    pipe::Pipe,
    rpc::{self, Message},
};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    sync::atomic::AtomicUsize,
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(12);

fn model(listener: TcpListener, dir: PathBuf) {
    for index in 0..3 {
        let (mut socket, _) = listener.accept().unwrap();
        socket.set_read_timeout(Some(WAIT)).unwrap();
        let mut reader = BufReader::new(&socket);
        let mut len = 0;
        for line in reader.by_ref().lines() {
            let line = line.unwrap();
            if line.is_empty() {
                break;
            }
            if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                len = n.trim().parse().unwrap()
            }
        }
        let mut bytes = vec![0; len];
        reader.read_exact(&mut bytes).unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["model"], "tarot-test");
        assert_eq!(body["max_tokens"], 960);
        // 在模型入口验证两种请求都保留了星语指令和本次牌面。
        let messages = body["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0]["role"], "system");
        let system = messages[0]["content"].as_str().unwrap();
        assert!(system.contains("韦特") && system.contains("今天就能试"));
        assert!(system.contains("这张牌") && !system.contains("牌阵能量总览"));
        assert_eq!(messages[1]["role"], "user");
        let input = messages[1]["content"].as_str().unwrap();
        for detail in ["测试牌阵", "新月", "[指引] 愚者", "正位"] {
            assert!(input.contains(detail), "缺少 {detail}");
        }
        if index == 2 {
            assert_ne!(body["stream"], true);
            write!(socket,"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{}",json!({"choices":[{"message":{"content":"兼容结果"}}],"usage":{"prompt_tokens":5,"completion_tokens":3}})).unwrap();
            continue;
        }
        assert_eq!(body["stream"], true);
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let delta = |s: &str| format!("data: {}\n\n", json!({"choices":[{"delta":{"content":s}}]}));
        if index == 1 {
            socket.write_all(delta("未完成片段").as_bytes()).unwrap();
            continue;
        }
        socket.write_all(delta("星语").as_bytes()).unwrap();
        let start = Instant::now();
        while !dir.join("first-rendered").exists() {
            assert!(start.elapsed() < WAIT, "首段未在模型完成前抵达 Slint");
            std::thread::sleep(Duration::from_millis(10));
        }
        write!(
            socket,
            "{}data: {}\n\ndata: [DONE]\n\n",
            delta("指引"),
            json!({"usage":{"prompt_tokens":6,"completion_tokens":2}})
        )
        .unwrap();
    }
}

#[test]
#[ignore = "由星语 scripts/test_stream.ps1 准备临时配置与测试进程"]
fn tarot_stream_e2e() {
    use lumi_core::config::{AppConfig, BubbleAiProviderProfile};
    let root = AppConfig::data_dir();
    assert!(
        root.starts_with(std::env::temp_dir())
            && root
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("tarot-e2e-")
    );
    std::fs::create_dir(&root).unwrap();
    let plugin = root.join("plugins/tarot");
    std::fs::create_dir_all(&plugin).unwrap();
    let exe = plugin.join("plugin-tarot.exe");
    std::fs::copy(std::env::var_os("TAROT_TEST_EXE").unwrap(), &exe).unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/plugin-tarot");
    std::fs::copy(src.join("manifest.json"), plugin.join("manifest.json")).unwrap();
    std::fs::create_dir_all(plugin.join("assets")).unwrap();
    std::fs::copy(src.join("assets/icon.png"), plugin.join("assets/icon.png")).unwrap();
    let candidate = crate::dev_config::load_installed_candidates(&root)
        .unwrap()
        .remove("tarot")
        .unwrap();
    let gate = Gate::load(&root, &candidate, Arc::new(AtomicBool::new(false)))
        .unwrap()
        .unwrap();
    let connection = gate.connect();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut cfg = AppConfig::default();
    cfg.island.bubble_ai.provider = "custom".into();
    cfg.island.bubble_ai.profiles.insert(
        "custom".into(),
        BubbleAiProviderProfile {
            api_key: "fake".into(),
            model: "tarot-test".into(),
            base_url: format!("http://{}", listener.local_addr().unwrap()),
            ..Default::default()
        },
    );
    cfg.save(&AppConfig::path().unwrap()).unwrap();
    gate.change(
        &root,
        Some(Grant {
            identity: gate.identity.clone(),
            route: "custom".into(),
            day: 2000,
            rpm: 6,
        }),
    )
    .unwrap();
    let dir = root.clone();
    let server = std::thread::spawn(move || model(listener, dir));
    let pid = std::process::id();
    let name = format!(r"\\.\pipe\tarot-e2e-{pid}");
    let mut pipe = Pipe::listen(&name).unwrap();
    let mut child = std::process::Command::new(&exe)
        .args([
            "--ignored",
            "--exact",
            "stream_tests::tarot_pipe_child",
            "--nocapture",
        ])
        .env("TAROT_TEST_PIPE", &name)
        .env("TAROT_HOST_PID", pid.to_string())
        .spawn()
        .unwrap();
    assert_eq!(pipe.accept(WAIT).unwrap(), child.id());
    let mut call = || {
        let Message::Call(c) = pipe.receive(WAIT).unwrap() else {
            panic!()
        };
        c
    };
    let hello = call();
    assert_eq!(hello.params["plugin_id"], "tarot");
    pipe.send(
        &Message::success(hello.id.unwrap(), json!({"protocol":1,"generation":1})),
        WAIT,
    )
    .unwrap();
    pipe.send(&Message::call(None,rpc::SNAPSHOT,json!({"data_dir":root,"config":{"schema_version":1,"revision":1,"values":{"use_host_ai":true,"fetch_rws_images":false}}})),WAIT).unwrap();
    let Message::Call(ready) = pipe.receive(WAIT).unwrap() else {
        panic!()
    };
    assert_eq!(ready.method, rpc::READY);
    pipe.send(&Message::success(ready.id.unwrap(), Value::Null), WAIT)
        .unwrap();
    let (tx, rx) = std::sync::mpsc::sync_channel(64);
    let inflight = Arc::new(AtomicUsize::new(0));
    for index in 0..5 {
        let request = loop {
            let Message::Call(c) = pipe.receive(WAIT).unwrap() else {
                panic!()
            };
            if c.id.is_some() {
                break c;
            }
        };
        let id = request.id.unwrap();
        assert_eq!(
            request.method,
            if index == 3 {
                rpc::AI_GENERATE
            } else {
                rpc::AI_STREAM
            }
        );
        if index == 2 {
            pipe.send(
                &Message::failure(id, -32602, "unknown plugin RPC method"),
                WAIT,
            )
            .unwrap();
            continue;
        }
        if index == 1 {
            gate.change(
                &root,
                Some(Grant {
                    identity: gate.identity.clone(),
                    route: "custom".into(),
                    day: 5000,
                    rpm: 6,
                }),
            )
            .unwrap();
        }
        pipe.send(&Message::success(9999, Value::Null), WAIT)
            .unwrap();
        pipe.send(
            &Message::call(
                None,
                rpc::AI_DELTA,
                json!({"request_id":9999,"text":"无关消息"}),
            ),
            WAIT,
        )
        .unwrap();
        if index == 4 {
            gate.change(&root, None).unwrap();
        }
        let immediate = crate::session::spawn_plugin_ai_request(
            id,
            &candidate.manifest,
            &request.method,
            request.params,
            Some(&connection),
            &inflight,
            &tx,
        );
        if index == 4 {
            pipe.send(&immediate.expect("撤销后应在调用模型前拒绝"), WAIT)
                .unwrap();
            continue;
        }
        assert!(immediate.is_none(), "{immediate:?}");
        loop {
            let (session, frame) = rx.recv_timeout(WAIT).unwrap();
            assert!(session.valid());
            pipe.send(&frame, WAIT).unwrap();
            if !matches!(frame, Message::Call(_)) {
                break;
            }
        }
    }
    let status = child.wait().unwrap();
    std::fs::remove_file(&exe).unwrap();
    assert!(status.success());
    server.join().unwrap();
    let usage = lumi_core::ai_usage::shared::today().unwrap();
    let stats = &usage.sources["plugin:tarot"];
    assert_eq!(
        (
            stats.succeeded,
            stats.failed,
            stats.requests,
            stats.reserved
        ),
        (2, 1, 3, 0)
    );
}
