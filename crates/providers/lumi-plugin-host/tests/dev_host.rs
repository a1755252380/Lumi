use std::{
    fs, io,
    path::Path,
    thread,
    time::{Duration, Instant},
};

use lumi_plugin_host::DevHost;
use lumi_sdk::{
    Client,
    pipe::Pipe,
    rpc::{self, Message},
    slots::{ACTION_INVOKE, SLOT_UPSERT},
};
use serde_json::{Map, Value, json};

const WAIT: Duration = Duration::from_secs(12);

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("--assistant-desktop-test") => {
            // 仅显式实机验收使用。测试脚本创建独立临时目录，绝不连接已安装宿主。
            let root = std::path::PathBuf::from(args.next().ok_or("missing test directory")?);
            if !root.join(".assistant-desktop-test").is_file() {
                return Err("missing isolated test marker".into());
            }
            let endpoint = format!(r"\\.\pipe\lumi-desktop-test-{}", std::process::id());
            let _host = DevHost::start_at(root, &endpoint)?;
            for input in io::stdin().lines() {
                let input = input?;
                let Some((op, id)) = input.split_once(' ') else {
                    break;
                };
                let discover = || {
                    call(
                        &endpoint,
                        "extensions.assistant_windows",
                        json!({"name":id}),
                    )
                };
                let result = (|| -> io::Result<Value> {
                    let preview = discover()?["windows"][0].clone();
                    if op == "discover" {
                        return Ok(json!(preview["id"] == id));
                    }
                    if preview["id"] != id {
                        return Err(io::Error::other("plugin unavailable"));
                    }
                    let open = || call(&endpoint, "extensions.assistant_open", preview.clone());
                    match op {
                        "open" => {
                            let queued = open()?["queued"] == true;
                            Ok(json!(queued && open().is_err()))
                        }
                        "stop" => {
                            call(&endpoint, "extensions.stop", json!({"id":id}))?;
                            let hidden = discover()?["windows"] == json!([]);
                            call(&endpoint, "extensions.reload", json!({"id":id}))?;
                            // 不能重新申请票据再测旧票据，否则会掩盖停用时没有撤权的问题。
                            wait_until(|| {
                                call(&endpoint, "extensions.list", json!({})).ok().filter(|v| {
                                    v["entries"].as_array().is_some_and(|entries| {
                                        entries.iter().any(|e| e["id"] == id && e["state"] == "running")
                                    })
                                })
                            });
                            let revoked = open().is_err();
                            call(&endpoint, "extensions.stop", json!({"id":id}))?;
                            Ok(json!(hidden && revoked))
                        }
                        _ => Err(io::Error::other("invalid test operation")),
                    }
                })();
                println!("desktop-test {:?}", result);
            }
        }
        Some("--standalone-host") => {
            let root = args.next().unwrap().into();
            let endpoint = args.next().unwrap();
            let _host = DevHost::start_at(root, &endpoint)?;
            thread::sleep(Duration::from_secs(30));
        }
        Some("--management-probe") => {
            let endpoint = args.next().unwrap();
            let host_pid = args.next().unwrap().parse()?;
            let mut pipe = open(&endpoint, Some(host_pid))?;
            let request = Message::call(Some(1), "extensions.list", Value::Null);
            let reply = pipe.send(&request, WAIT).and_then(|()| pipe.receive(WAIT));
            assert!(reply.is_err(), "management accepted a different executable");
        }
        Some(arg) if arg.starts_with("--aether-pipe=") => {
            if let Err(error) = plugin() {
                let exe = std::env::current_exe()?;
                fs::write(exe.with_extension("error"), format!("{error:?}"))?;
                return Err(error.into());
            }
        }
        _ => {
            assistant_window()?;
            managed_plugins()?;
            if let Some(package) = std::env::var_os("AETHER_TEST_SALARY_PACKAGE") {
                salary_smoke(Path::new(&package))?;
            }
            if let Some(exe) = std::env::var_os("AETHER_TEST_WALLPAPER_EXE") {
                wallpaper_smoke(Path::new(&exe))?;
            }
            if let Some(exe) = std::env::var_os("AETHER_TEST_WEATHER_EXE") {
                weather_smoke(Path::new(&exe))?;
            }
            println!(
                "dev_host: nine managed sessions, config, Reload, graceful stop, crash recovery, job reaping and management authorization passed"
            );
        }
    }
    Ok(())
}

fn salary_smoke(package: &Path) -> Result<(), Box<dyn std::error::Error>> {
    use lumi_sdk::slots::SlotContent;

    let root = tempfile::tempdir()?;
    let endpoint = format!(r"\\.\pipe\lumi-salary-test-{}", std::process::id());
    let host = DevHost::start_at(root.path().to_owned(), &endpoint)?;
    let install = call(&endpoint, "store.install_local", json!({"path": package}))?;
    assert_eq!(install["installed_id"], "salary");
    wait_until(|| {
        let list = call(&endpoint, "extensions.list", json!({})).unwrap();
        let entry = &list["entries"][0];
        assert_ne!(entry["state"], "failed", "{entry}");
        (entry["state"] == "running").then_some(())
    });
    assert!(host.slots().is_empty());

    // 全天班次与固定计薪天数让周末、夜间和不同月份都能验证同一速率。
    let change = |revision, enabled, show_compact| {
        call(&endpoint, "config.write", json!({
            "id": "salary",
            "config": {
                "schema_version": 1,
                "revision": revision,
                "values": {
                    "enabled": enabled,
                    "monthly_pay": 36000.0,
                    "monthly_auto_paid_days": false,
                    "display_mode": if revision == 0 { "daily" } else { "monthly" },
                    "start_minute": 0,
                    "work_minutes": 1440,
                    "skip_weekends": false,
                    "skip_statutory_holidays": false,
                    "paid_days": 20.0,
                    "show_compact": show_compact,
                    "unit": "minute"
                }
            }
        }))
    };

    let snapshot = |revision| wait_until(|| {
        host.slots().into_iter().find_map(|slot| match slot.content {
            SlotContent::Metric(value) if value.revision == revision => Some(value),
            _ => None,
        })
    });
    assert_eq!(change(0, true, true)?["queued"], true);
    let first = snapshot(1);
    assert_eq!(first.title, "今日收入");
    assert!(first.show_compact);
    let rate = first.rate.unwrap();
    assert_eq!(rate.interval_seconds, 60);
    assert!((rate.value - 1.25).abs() < 1e-9);
    assert_eq!(change(1, false, true)?["queued"], true);
    wait_until(|| host.slots().is_empty().then_some(()));
    assert_eq!(change(2, true, false)?["queued"], true);
    let monthly = snapshot(3);
    assert_eq!(monthly.title, "本月收入");
    assert!(!monthly.show_compact);
    call(&endpoint, "extensions.stop", json!({"id": "salary"}))?;
    wait_until(|| host.slots().is_empty().then_some(()));
    println!("salary smoke: installed real package, applied settings over IPC, and cleared snapshots on disable and stop");
    Ok(())
}

fn wallpaper_smoke(exe: &Path) -> Result<(), Box<dyn std::error::Error>> {
    use lumi_sdk::rpc::{SidecarAnchor, SidecarEdge};
    use windows::{
        Win32::{
            Foundation::{HWND, RECT},
            UI::WindowsAndMessaging::{FindWindowExW, GetWindowRect, IsWindowVisible},
        },
        core::w,
    };

    let title = w!("Lumi · 光影随行");
    let panels = || {
        let mut previous = HWND::default();
        let mut windows = Vec::new();
        while let Ok(hwnd) = unsafe { FindWindowExW(None, previous, None, title) } {
            windows.push(hwnd);
            previous = hwnd;
        }
        windows
    };
    let existing = panels();
    let root = tempfile::tempdir()?;
    let directory = root.path();
    let empty_wallpapers = directory.join("images");
    fs::create_dir(&empty_wallpapers)?;
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../plugins/plugin-wallpaper/manifest.json").canonicalize()?;
    fs::write(directory.join("dev_plugins.json"), serde_json::to_vec(&json!({
        "enabled": true, "plugins": {"wallpaper": {"manifest": manifest, "executable": exe.canonicalize()?}}
    }))?)?;
    let config = directory.join("dev-plugin-config/wallpaper");
    fs::create_dir_all(&config)?;
    fs::write(config.join("config.json"), serde_json::to_vec(&json!({
        "schema_version": 1, "revision": 1,
        "values": {
            "auto_mute_on_music": false, "auto_theme_from_wallpaper": false,
            "native_dir": empty_wallpapers, "we_workshop_dir": empty_wallpapers,
        }
    }))?)?;

    let endpoint = format!(r"\\.\pipe\lumi-wallpaper-test-{}", std::process::id());
    let host = DevHost::start_at(directory.to_owned(), &endpoint)?;
    let slot = wait_until(|| host.slots().into_iter().find(|slot| slot.key.plugin_id == "wallpaper"));
    assert_eq!(slot.spec.surface, Some(lumi_sdk::SlotSurface::PanelTab));
    let anchor = |top| Some(SidecarAnchor { bounds: [325, top, 500, top + 32], dpi: 96, edge: SidecarEdge::Top });
    host.set_sidecar_anchor(anchor(0));
    assert!(host.slot_action(&slot.key));
    let (window, first) = wait_until(|| {
        let hwnd = panels().into_iter().find(|window| !existing.contains(window))?;
        let mut bounds = RECT::default();
        unsafe { GetWindowRect(hwnd, &mut bounds) }.ok()?;
        unsafe { IsWindowVisible(hwnd) }.as_bool().then_some((hwnd, bounds))
    });
    host.set_sidecar_anchor(anchor(55));
    wait_until(|| {
        let mut bounds = RECT::default();
        unsafe { GetWindowRect(window, &mut bounds) }.ok()?;
        (bounds.top > first.top && unsafe { IsWindowVisible(window) }.as_bool()).then_some(())
    });
    host.set_sidecar_anchor(None);
    wait_until(|| (!unsafe { IsWindowVisible(window) }.as_bool()).then_some(()));
    host.set_sidecar_anchor(anchor(55));
    assert!(host.slot_action(&slot.key));
    wait_until(|| unsafe { IsWindowVisible(window) }.as_bool().then_some(()));
    click_wallpaper_test_window()?;
    wait_until(|| (!unsafe { IsWindowVisible(window) }.as_bool()).then_some(()));
    println!("wallpaper smoke: real Slint process followed a moving Win32 anchor and hid on anchor removal and an outside click");
    Ok(())
}

fn click_wallpaper_test_window() -> windows::core::Result<()> {
    use windows::{
        Win32::{
            Foundation::{HWND, POINT},
            UI::{
                Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN,
                    MOUSEEVENTF_LEFTUP, MOUSEINPUT, SendInput},
                WindowsAndMessaging::{CreateWindowExW, DestroyWindow, GetCursorPos, HWND_TOPMOST,
                    SetCursorPos, SetWindowPos, SWP_NOACTIVATE, SWP_SHOWWINDOW,
                    WindowFromPoint, WS_EX_TOOLWINDOW, WS_POPUP},
            },
        },
        core::{Error, w},
    };

    // 只允许点击本测试拥有的窗口，并在测试完成后恢复指针位置。
    struct Target(HWND, POINT);
    impl Drop for Target {
        fn drop(&mut self) {
            unsafe {
                let _ = SetCursorPos(self.1.x, self.1.y);
                let _ = DestroyWindow(self.0);
            }
        }
    }
    let mut original = POINT::default();
    unsafe { GetCursorPos(&mut original)? };
    let hwnd = unsafe { CreateWindowExW(
        WS_EX_TOOLWINDOW, w!("BUTTON"), w!("Lumi Sidecar test"), WS_POPUP,
        2, 2, 24, 24, None, None, None, None,
    )? };
    let target = Target(hwnd, original);
    let point = POINT { x: 12, y: 12 };
    unsafe {
        SetWindowPos(target.0, HWND_TOPMOST, 2, 2, 24, 24, SWP_NOACTIVATE | SWP_SHOWWINDOW)?;
        if WindowFromPoint(point) != target.0 {
            return Err(Error::new(windows::core::HRESULT(0x80004005_u32 as i32), "Sidecar test window is obstructed"));
        }
        SetCursorPos(point.x, point.y)?;
        let mut cursor = POINT::default();
        GetCursorPos(&mut cursor)?;
        if cursor != point || WindowFromPoint(cursor) != target.0 {
            return Err(Error::new(windows::core::HRESULT(0x80004005_u32 as i32), "Sidecar test cursor moved"));
        }
        let send = |flags| SendInput(&[INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: flags, ..Default::default() } },
        }], std::mem::size_of::<INPUT>() as i32);
        if send(MOUSEEVENTF_LEFTDOWN) != 1 {
            return Err(Error::from_win32());
        }
        thread::sleep(Duration::from_millis(80));
        if send(MOUSEEVENTF_LEFTUP) != 1 {
            return Err(Error::from_win32());
        }
    }
    Ok(())
}

fn weather_smoke(exe: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let directory = root.path();
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../plugins/plugin-weather/manifest.json")
        .canonicalize()?;
    fs::write(
        directory.join("dev_plugins.json"),
        serde_json::to_vec(&json!({
            "enabled": true, "plugins": {"weather": {"manifest": manifest, "executable": exe.canonicalize()?}}
        }))?,
    )?;
    let config_dir = directory.join("dev-plugin-config/weather");
    fs::create_dir_all(&config_dir)?;
    fs::write(
        config_dir.join("config.json"),
        serde_json::to_vec(&json!({
            "schema_version": 1, "revision": 1, "values": {"enabled": true, "city": "London", "refresh_interval_mins":30}
        }))?,
    )?;
    let endpoint = format!(r"\\.\pipe\lumi-weather-test-{}", std::process::id());
    let host = DevHost::start_at(directory.to_owned(), &endpoint)?;
    let first = wait_until(|| {
        let cards = host.slots();
        (cards.len() == 2).then(|| cards[0].clone())
    });
    assert!(host.slot_action(&first.key));
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let cards = host.slots();
        if let Some(status) = cards
            .iter()
            .find(|slot| slot.key.address.slot_id == "current")
        {
            let detail = status.content.detail();
            if detail != "正在获取天气" {
                println!("weather smoke forecast: {detail}");
                break;
            }
        }
        if Instant::now() >= deadline {
            println!("weather smoke forecast: service still pending at the smoke test deadline");
            break;
        }
        thread::sleep(Duration::from_millis(150));
    }
    let change = |revision, enabled, city| {
        call(
            &endpoint,
            "config.write",
            json!({
                "id": "weather", "config": {"schema_version": 1, "revision": revision,
                    "values": {"enabled": enabled, "city": city, "refresh_interval_mins": 30}}
            }),
        )
    };
    assert_eq!(change(1, false, "London")?["queued"], true);
    wait_until(|| host.slots().is_empty().then_some(()));
    assert!(!host.slot_action(&first.key));
    assert_eq!(change(2, true, "Paris")?["queued"], true);
    wait_until(|| {
        let cards = host.slots();
        (cards.len() == 2
            && cards
                .iter()
                .all(|card| card.content.title().starts_with("Paris")))
        .then_some(())
    });
    call(&endpoint, "extensions.stop", json!({"id":"weather"}))?;
    assert!(host.slots().is_empty());
    println!(
        "weather smoke: real executable published status/grid and applied enable/city changes over IPC"
    );
    Ok(())
}

// 新会话在 ready 后即可收到材质快照，不能把通知误当成下一条请求的应答。
fn receive_fixture(client: &mut Client, directory: &Path, tag: &str, timeout: Duration) -> io::Result<Message> {
    loop {
        let message = client.receive(timeout)?;
        if let Message::Call(call) = &message {
            if call.method == rpc::PANEL_OPEN_STANDALONE {
                assert!(tag.starts_with("fixture-window-"));
                assert!(call.id.is_none());
                assert_eq!(call.params, json!({}));
                fs::write(directory.join(format!("{tag}.window")), "empty")?;
                continue;
            }
            if call.method == lumi_sdk::surface::CHANGED {
                assert!(tag.starts_with("fixture-1-"));
                assert!(call.id.is_none());
                let update: lumi_sdk::surface::Update = serde_json::from_value(call.params.clone())?;
                assert_eq!(update.standalone.material, lumi_sdk::surface::Material::Metal);
                fs::write(directory.join(format!("{tag}.surface")), format!("{:?}",update.embedded.material))?;
                continue;
            }
            if call.method == rpc::THEME_CHANGED {
                assert!(!tag.starts_with("fixture-1-"));
                let old: rpc::ThemeChanged = serde_json::from_value(call.params.clone())?;
                fs::write(directory.join(format!("{tag}.legacy")), old.light.to_string())?;
                continue;
            }
        }
        return Ok(message);
    }
}

fn plugin() -> io::Result<()> {
    let exe = std::env::current_exe()?;
    let id = exe
        .file_stem()
        .unwrap()
        .to_str()
        .unwrap()
        .strip_prefix("plugin-")
        .unwrap();
    let directory = exe.parent().unwrap();
    let mut client = Client::from_host_args(id)?;
    let pid = std::process::id();
    let tag = format!("{id}-{pid}");
    let initial = client.snapshot.config.values["label"]
        .as_str()
        .unwrap()
        .to_owned();
    let request = client.ready()?;
    receive_fixture(&mut client, directory, &tag, WAIT)?.result(request)?;
    let request = client.request(rpc::PING, Value::Null)?;
    receive_fixture(&mut client, directory, &tag, WAIT)?.result(request)?;
    let rejected = client.request(
        SLOT_UPSERT,
        json!({
            "address": {"slot_id":"exclusive", "item_id":"sample"},
            "content": {"template":"progress", "title":"unexpected", "detail":"", "fraction":0.5}
        }),
    )?;
    assert!(receive_fixture(&mut client, directory, &tag, WAIT)?.result(rejected).is_err());
    let registered = client.request(
        SLOT_UPSERT,
        json!({
            "address": {"slot_id":"exclusive", "item_id":"sample"},
            "content": {"template":"status", "title":id, "detail":initial}
        }),
    )?;
    receive_fixture(&mut client, directory, &tag, WAIT)?.result(registered)?;
    if id == "fixture-0" {
        client.notify(rpc::PANEL_OVERLAY, json!({
            "token": pid, "kind": "confirm", "message": "测试确认"
        }))?;
    }
    if id == "fixture-8" || id == "fixture-7" {
        let request = client.request(rpc::PERSONA_CURRENT, Value::Null)?;
        let result = receive_fixture(&mut client, directory, &tag, WAIT)?.result(request);
        if id == "fixture-8" {
            assert_eq!(result?, json!({"binding":null,"revision":0}));
        } else {
            assert!(result.is_err());
        }
    }
    fs::write(directory.join(format!("{tag}.ready")), initial)?;
    let crash = directory.join(format!("{tag}.crash"));
    loop {
        if crash.exists() {
            std::process::exit(1);
        }
        let frame = match receive_fixture(&mut client, directory, &tag, Duration::from_millis(100)) {
            Err(error) if error.kind() == io::ErrorKind::TimedOut => continue,
            result => result?,
        };
        let Message::Call(call) = frame else { continue };
        if matches!(call.method.as_str(), "settings.query" | "settings.action") {
            let disabled = call.method == "settings.query";
            if !disabled {
                assert_eq!(call.params, json!({"key":"model","action":"download"}));
            }
            client.notify("settings.options", json!({"model":[
                {"value":"auto","disabled":false},
                {"value":"local","disabled":disabled,"hint":if disabled {"未下载"} else {""}}
            ]}))?;
            continue;
        }
        if call.method == rpc::PERSONA_CHANGED {
            assert_eq!(id, "fixture-8");
            let state: rpc::PersonaBinding = serde_json::from_value(call.params)?;
            let status = match state.binding {
                Some(key) => { assert_eq!(key.len(), 64); "bound" }
                None => "revoked",
            };
            fs::write(directory.join(format!("{tag}.persona")), status)?;
            continue;
        }
        if call.method == rpc::PANEL_OVERLAY_RESULT {
            assert_eq!(call.params, json!({"token": pid, "confirmed": true}));
            fs::write(directory.join(format!("{tag}.overlay")), b"confirmed")?;
            continue;
        }
        let Some(request) = call.id else { continue };
        match call.method.as_str() {
            rpc::PING => client.reply(request, Value::Null)?,
            rpc::CONFIG_APPLY => {
                fs::write(
                    directory.join(format!("{tag}.config")),
                    call.params["values"]["label"].as_str().unwrap(),
                )?;
                client.reply(request, Value::Null)?;
            }
            ACTION_INVOKE => {
                assert_eq!(call.params["action"], "refresh");
                assert_eq!(call.params["address"]["item_id"], "sample");
                fs::write(directory.join(format!("{tag}.action")), b"refresh")?;
                client.reply(request, Value::Null)?;
            }
            rpc::SHUTDOWN => {
                fs::write(directory.join(format!("{tag}.stopped")), b"graceful")?;
                client.reply(request, Value::Null)?;
                return Ok(());
            }
            _ => client.reject(request, -32601, "unknown method")?,
        }
    }
}

// 真实管道和独立进程，测试插件只写接收标记，不弹窗口。
fn assistant_window() -> Result<(), Box<dyn std::error::Error>> {
    let exe = std::env::current_exe()?;
    let root = tempfile::tempdir_in(exe.parent().unwrap())?;
    let id = "fixture-window";
    let directory = root.path().join("plugins").join(id);
    fs::create_dir_all(&directory)?;
    let filename = "plugin-fixture-window.exe";
    fs::hard_link(&exe, directory.join(filename))?;
    fs::write(directory.join("manifest.json"), serde_json::to_vec(&json!({
        "manifest_version":1,"id":id,"name":"测试窗口","version":"1.0.0",
        "kind":"sidecar","autostart":false,"entry":filename,"protocol":{"min":1,"max":1},
        "capabilities":[rpc::STANDALONE_WINDOW_CAPABILITY],
        "settings_schema":[{"key":"label","label":"Label","type":"text","default":"first"}],
        "slots":[{"id":"exclusive","mode":"exclusive","group":"sample","template":"status"}]
    }))?)?;
    let endpoint = format!(r"\\.\pipe\lumi-window-test-{}", std::process::id());
    let _host = DevHost::start_at(root.path().to_owned(), &endpoint)?;
    let discover = || call(&endpoint, "extensions.assistant_windows", json!({"name":"测试窗口"}));
    let preview = discover()?["windows"][0].clone();
    assert_eq!(preview["id"], id);
    assert!(marker(&directory, id, "ready", "first").is_none());
    let open = || call(&endpoint, "extensions.assistant_open", preview.clone());
    assert_eq!(open()?["queued"], true);
    wait_until(|| marker(&directory, id, "window", "empty"));
    wait_until(|| marker(&directory, id, "ready", "first"));
    assert!(open().is_err());
    let second = discover()?["windows"][0].clone();
    call(&endpoint, "extensions.stop", json!({"id":id}))?;
    assert!(call(&endpoint, "extensions.assistant_open", second).is_err());
    assert_eq!(discover()?["windows"], json!([]));
    println!("assistant: installed on-demand window, empty payload, replay and revocation passed");
    Ok(())
}

fn managed_plugins() -> Result<(), Box<dyn std::error::Error>> {
    let exe = std::env::current_exe()?;
    let root = tempfile::tempdir_in(exe.parent().unwrap())?;
    let directory = root.path();
    let mut plugins = Map::new();
    for index in 0..9 {
        let id = format!("fixture-{index}");
        let filename = format!("plugin-{id}.exe");
        let plugin = directory.join(&filename);
        fs::hard_link(&exe, &plugin)?;
        let manifest = directory.join(format!("{id}.json"));
        fs::write(
            &manifest,
            serde_json::to_vec(&json!({
                "manifest_version": 1, "id": id, "name": id, "version": "0.1.0",
                "kind": if index==8 || index==1 {"sidecar"} else {"data"},
                "autostart": true,
                "capabilities": if index==8 {vec![rpc::PERSONA_BINDING]} else if index==1 {vec![lumi_sdk::surface::CAPABILITY]} else {vec![]},
                "entry": filename, "protocol": {"min": 1, "max": 1},
                "settings_schema": [
                    {"key":"label","label":"Label","type":"text","default":"first"},
                    {"key":"model","label":"Model","type":"enum","options":["auto","local"],
                     "default":"auto","dynamic_options":true,"actions":[{"id":"download","label":"下载"}]}
                ],
                "slots": [
                    {"id": "exclusive", "mode": "exclusive", "group": "sample", "template": "status", "action": "refresh"},
                    {"id": "queued", "mode": "queued", "group": "sample", "template": "status"},
                    {"id": "preemptive", "mode": "preemptive", "group": "sample", "template": "status"},
                    {"id": "grid", "mode": "grid", "group": "sample", "template": "status"}
                ]
            }))?,
        )?;
        plugins.insert(id, json!({"manifest": manifest, "executable": plugin}));
    }
    let mapping = serde_json::to_vec(&json!({"enabled": true, "plugins": plugins}))?;
    let mapping_path = directory.join("dev_plugins.json");
    fs::write(&mapping_path, &mapping)?;
    let endpoint = format!(r"\\.\pipe\lumi-dev-test-{}", std::process::id());
    let host = DevHost::start_at(directory.to_owned(), &endpoint)?;
    assert_eq!(
        wait_until(|| {
            let list = call(&endpoint, "extensions.list", Value::Null).expect("management request");
            assert_eq!(list["diagnostic"], "");
            if list["entries"]
                .as_array()?
                .iter()
                .any(|entry| entry["state"] == "failed")
            {
                let errors = fs::read_dir(directory)
                    .unwrap()
                    .flatten()
                    .filter_map(|entry| {
                        let path = entry.path();
                        (path.extension()?.to_str()? == "error")
                            .then(|| fs::read_to_string(path).unwrap())
                    })
                    .collect::<Vec<_>>();
                panic!("plugin launch failed: {list}; plugin errors: {errors:?}");
            }
            list["entries"].as_array().filter(|entries| {
                entries.len() == 9 && entries.iter().all(|entry| entry["state"] == "running")
            })?;
            Some(9)
        }),
        9
    );
    // 真正的命名管道订阅和撤权，等待 ready 文件避免与握手首个请求竞态。
    wait_until(|| marker(directory, "fixture-8", "ready", "first"));
    let mut config = lumi_core::config::AppConfig::default();
    config.aesthetics.unified_material = "metal".into();
    config.general.settings_material = "paper".into();
    host.sync_surfaces(&config);
    host.broadcast_theme(true);
    let themed = wait_until(|| marker(directory, "fixture-1", "surface", "Paper"));
    wait_until(|| marker(directory, "fixture-0", "legacy", "true"));
    config.general.settings_material = "original".into();
    host.sync_surfaces(&config);
    assert_eq!(wait_until(|| marker(directory, "fixture-1", "surface", "Metal")), themed);
    config.general.settings_material = "paper".into();
    host.sync_surfaces(&config);
    assert_eq!(wait_until(|| marker(directory, "fixture-1", "surface", "Paper")), themed);
    config.plugins.share_persona_binding = true;
    host.sync_persona(&config);
    wait_until(|| marker(directory, "fixture-8", "persona", "bound"));
    config.plugins.share_persona_binding = false;
    host.sync_persona(&config);
    wait_until(|| marker(directory, "fixture-8", "persona", "revoked"));

    let id = "fixture-0";
    let reordered = call(&endpoint, "slots.reorder", json!({
        "group": "capsule", "id": "fixture-0", "target": "fixture-1"
    }))?;
    assert_eq!(reordered["slot_order"]["capsule"][0], "fixture-1");
    let saved_order: Value = serde_json::from_slice(&fs::read(directory.join("slot-order.json"))?)?;
    assert_eq!(saved_order, reordered["slot_order"]);
    let first = wait_until(|| marker(directory, id, "ready", "first"));
    // 真实子进程经插件管道请求确认，只有对应管理会话能读取及应答。
    let overlay = wait_until(|| {
        let data = call(&endpoint, "extensions.overlay", json!({"id":id})).unwrap();
        (data["kind"] == "confirm").then_some(data)
    });
    assert_eq!(overlay["message"], "测试确认");
    assert!(call(&endpoint, "extensions.overlay", json!({"id":"fixture-1"}))?.is_null());
    let result = call(&endpoint, "extensions.overlay", json!({
        "id":id, "answer":{"token":overlay["token"], "confirmed":true}
    }))?;
    assert!(result.is_null());
    assert_eq!(wait_until(|| marker(directory, id, "overlay", "confirmed")), first);
    wait_until(|| (host.slots().len() == 9).then_some(()));
    let priority = |id: &str| host.slots().into_iter()
        .find(|slot| slot.key.plugin_id == id).unwrap().spec.priority;
    assert!(priority("fixture-1") > priority("fixture-0"));
    let first_slot = host
        .slots()
        .into_iter()
        .find(|slot| slot.key.plugin_id == id)
        .unwrap();
    assert!(host.slot_action(&first_slot.key));
    assert_eq!(
        wait_until(|| marker(directory, id, "action", "refresh")),
        first
    );
    let probe = std::process::Command::new(directory.join("plugin-fixture-0.exe"))
        .arg("--management-probe")
        .arg(&endpoint)
        .arg(std::process::id().to_string())
        .status()?;
    assert!(probe.success());
    call(&endpoint, "config.options", json!({"id":id,"refresh":true}))?;
    let disabled = || call(&endpoint, "config.options", json!({"id":id})).ok()?["model"][1]["disabled"].as_bool();
    wait_until(|| disabled().filter(|v| *v));
    let edit = json!({"id": id, "config": {
        "schema_version": 1, "revision": 0, "values": {"label":"second","model":"local"}
    }});
    assert!(call(&endpoint, "config.write", edit.clone()).is_err());
    assert!(call(&endpoint, "config.action", json!({"id":id,"key":"model","action":"unknown"})).is_err());
    call(&endpoint, "config.action", json!({"id":id,"key":"model","action":"download"}))?;
    wait_until(|| disabled().filter(|v| !*v));
    let new = call(&endpoint, "config.write", edit)?;
    assert_eq!(new["config"]["revision"], 1);
    assert_eq!(new["queued"], true);
    assert_eq!(
        wait_until(|| marker(directory, id, "config", "second")),
        first
    );
    assert!(
        call(
            &endpoint,
            "config.write",
            json!({"id": id, "config": {
                "schema_version": 1, "revision": 0, "values": {"label": "stale"}
            }})
        )
        .is_err()
    );
    fs::write(&mapping_path, b"{")?;
    assert!(call(&endpoint, "extensions.reload", json!({"id":id})).is_err());
    assert!(!directory.join(format!("{first}.stopped")).exists());
    fs::write(&mapping_path, mapping)?;
    call(&endpoint, "extensions.reload", json!({"id":id}))?;
    let second = wait_until(|| marker(directory, id, "ready", "second"));
    assert_ne!(first, second);
    assert!(!host.slot_action(&first_slot.key));
    let next_slot = host
        .slots()
        .into_iter()
        .find(|slot| slot.key.plugin_id == id)
        .unwrap();
    assert_ne!(first_slot.key, next_slot.key);
    assert!(directory.join(format!("{first}.stopped")).exists());
    fs::write(directory.join(format!("{second}.crash")), b"")?;
    let third = wait_until(|| marker_excluding(directory, id, "ready", "second", Some(&second)));
    assert_ne!(second, third);
    call(&endpoint, "extensions.stop", json!({"id":id}))?;
    assert!(directory.join(format!("{third}.stopped")).exists());
    assert!(host.slots().iter().all(|slot| slot.key.plugin_id != id));

    // 验证 extensions.scan 会热重载已变更的运行中插件，同时只更新已停止插件的元数据而不自动拉起。
    let running_id = "fixture-1";
    let running_before = wait_until(|| marker(directory, running_id, "ready", "first"));
    let bump_version = |plugin_id: &str, version: &str| -> io::Result<()> {
        let path = directory.join(format!("{plugin_id}.json"));
        let mut manifest: Value = serde_json::from_slice(&fs::read(&path)?)?;
        manifest["version"] = json!(version);
        fs::write(&path, serde_json::to_vec(&manifest)?)
    };
    bump_version(running_id, "0.2.0")?;
    bump_version(id, "0.2.0")?;
    let scanned = call(&endpoint, "extensions.scan", Value::Null)?;
    assert_eq!(scanned["reloaded"], 2);
    let running_after = wait_until(|| {
        marker_excluding(directory, running_id, "ready", "first", Some(&running_before))
    });
    assert_ne!(running_before, running_after);
    assert_eq!(wait_until(|| marker_excluding(directory, running_id, "surface", "Paper", Some(&running_before))), running_after);
    assert!(directory.join(format!("{running_before}.stopped")).exists());
    let list_after = call(&endpoint, "extensions.list", Value::Null)?;
    let entries = list_after["entries"].as_array().unwrap();
    let updated_running = entries.iter().find(|e| e["id"] == running_id).unwrap();
    assert_eq!(updated_running["version"], "0.2.0");
    let updated_stopped = entries.iter().find(|e| e["id"] == id).unwrap();
    assert_eq!(updated_stopped["version"], "0.2.0");
    assert_eq!(updated_stopped["state"], "stopped");

    // 再次扫描无变更时不应重复重启。
    let noop_scan = call(&endpoint, "extensions.scan", Value::Null)?;
    assert_eq!(noop_scan["reloaded"], 0);

    // 验证文件监听自动检测 plugins/<id>/manifest.json 变更并自动重载，无需手动调用 scan。
    let installed_id = "fixture-auto";
    let installed_dir = directory.join("plugins").join(installed_id);
    fs::create_dir_all(&installed_dir)?;
    let installed_exe_name = format!("plugin-{installed_id}.exe");
    fs::hard_link(&exe, installed_dir.join(&installed_exe_name))?;
    let installed_manifest_path = installed_dir.join("manifest.json");
    let write_installed_manifest = |version: &str| -> io::Result<()> {
        fs::write(
            &installed_manifest_path,
            serde_json::to_vec(&json!({
                "manifest_version": 1, "id": installed_id, "name": installed_id,
                "version": version, "kind": "data", "autostart": true, "entry": installed_exe_name,
                "protocol": {"min": 1, "max": 1},
                "settings_schema": [{"key": "label", "label": "Label", "type": "text", "default": "first"}],
                "slots": [{"id": "exclusive", "mode": "exclusive", "group": "sample", "template": "status"}]
            }))?,
        )
    };
    write_installed_manifest("0.1.0")?;
    let auto_first = wait_until(|| marker(&installed_dir, installed_id, "ready", "first"));
    write_installed_manifest("0.2.0")?;
    let auto_second = wait_until(|| {
        marker_excluding(&installed_dir, installed_id, "ready", "first", Some(&auto_first))
    });
    assert_ne!(auto_first, auto_second);
    assert!(installed_dir.join(format!("{auto_first}.stopped")).exists());
    let auto_list = call(&endpoint, "extensions.list", Value::Null)?;
    let auto_entry = auto_list["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == installed_id)
        .unwrap();
    assert_eq!(auto_entry["version"], "0.2.0");

    drop(host);
    for index in 1..9 {
        assert!(
            marker(
                directory,
                &format!("fixture-{index}"),
                "stopped",
                "graceful"
            )
            .is_some()
        );
    }
    let isolated = directory.join("isolated");
    fs::create_dir(&isolated)?;
    let isolated_exe = isolated.join("plugin-fixture-0.exe");
    fs::hard_link(&exe, &isolated_exe)?;
    let manifest = directory.join("fixture-0.json");
    fs::write(
        isolated.join("dev_plugins.json"),
        serde_json::to_vec(&json!({
            "enabled": true, "plugins": { (id): {"manifest": manifest, "executable": isolated_exe} }
        }))?,
    )?;
    let mut parent = std::process::Command::new(exe)
        .arg("--standalone-host")
        .arg(&isolated)
        .arg(format!("{endpoint}-isolated"))
        .spawn()?;
    let live = wait_until(|| marker(&isolated, id, "ready", "first"));
    let pid = live.rsplit_once('-').unwrap().1.parse()?;
    let process = watch_process(pid)?;
    parent.kill()?;
    parent.wait()?;
    let handle = windows::Win32::Foundation::HANDLE(
        std::os::windows::io::AsRawHandle::as_raw_handle(&process),
    );
    let exit = unsafe { windows::Win32::System::Threading::WaitForSingleObject(handle, 5000) };
    assert_eq!(exit, windows::Win32::Foundation::WAIT_OBJECT_0);
    Ok(())
}

fn watch_process(pid: u32) -> windows::core::Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::FromRawHandle;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_ACCESS_RIGHTS};
    let access = PROCESS_ACCESS_RIGHTS(windows::Win32::Storage::FileSystem::SYNCHRONIZE.0);
    Ok(unsafe {
        std::os::windows::io::OwnedHandle::from_raw_handle(OpenProcess(access, false, pid)?.0)
    })
}

fn marker(directory: &Path, id: &str, extension: &str, contents: &str) -> Option<String> {
    marker_excluding(directory, id, extension, contents, None)
}

fn marker_excluding(
    directory: &Path,
    id: &str,
    extension: &str,
    contents: &str,
    skip: Option<&str>,
) -> Option<String> {
    fs::read_dir(directory).ok()?.flatten().find_map(|entry| {
        let path = entry.path();
        let name = path.file_stem()?.to_str()?;
        (skip != Some(name)
            && name.starts_with(&format!("{id}-"))
            && path.extension()?.to_str()? == extension
            && fs::read_to_string(&path).ok()?.trim() == contents)
            .then(|| name.to_owned())
    })
}

fn call(endpoint: &str, method: &str, params: Value) -> io::Result<Value> {
    let mut pipe = open(endpoint, None)?;
    pipe.send(&Message::call(Some(1), method, params), WAIT)?;
    pipe.receive(WAIT)?.result(1)
}

fn open(endpoint: &str, expected_server: Option<u32>) -> io::Result<Pipe> {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match Pipe::open(endpoint, expected_server) {
            Ok(pipe) => return Ok(pipe),
            Err(error) if Instant::now() >= deadline => return Err(error),
            Err(_) => thread::sleep(Duration::from_millis(20)),
        }
    }
}

fn wait_until<T>(mut check: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for plugin state"
        );
        thread::sleep(Duration::from_millis(50));
    }
}
