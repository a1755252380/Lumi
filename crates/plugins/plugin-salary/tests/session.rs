//! 启动真实插件，用隔离的本地管道模拟宿主，验证隐私切换会撤销已发布的数据。
use lumi_sdk::{
    PROTOCOL_VERSION,
    pipe::Pipe,
    rpc::{self, Message},
    slots::{ACTION_INVOKE, SLOT_REMOVE, SLOT_UPSERT, SlotAddress, SlotUpdate},
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, io, process::Command, time::Duration};

#[test]
fn privacy_withdraws_all_money_slots() -> io::Result<()> {
    let timeout = Duration::from_secs(5);
    let pid = std::process::id();
    let id = format!(
        "salary-test-{pid}-{}",
        chrono::Local::now().timestamp_micros()
    );
    let dir = std::env::temp_dir().join(&id);
    let name = format!(r"\\.\pipe\{id}");
    let mut pipe = Pipe::listen(&name)?;
    let mut child = Command::new(env!("CARGO_BIN_EXE_plugin-salary"))
        .arg(format!("--aether-pipe={name}"))
        .arg(format!("--aether-host-pid={pid}"))
        .spawn()?;
    assert_eq!(pipe.accept(timeout)?, child.id());
    let Message::Call(hello) = pipe.receive(timeout)? else {
        panic!()
    };
    assert_eq!(hello.method, rpc::HELLO);
    assert_eq!(hello.params["plugin_id"], "salary");
    pipe.send(
        &Message::success(
            hello.id.unwrap(),
            json!({"protocol":PROTOCOL_VERSION,"generation":1}),
        ),
        timeout,
    )?;
    let config = json!({"schema_version":1,"revision":1,"values":{"enabled":true,"monthly_pay":12000,"skip_weekends":false,"skip_statutory_holidays":false,"circuit_breaker_enabled":false,"show_compact":true}});
    pipe.send(
        &Message::call(None, rpc::SNAPSHOT, json!({"data_dir":dir,"config":config})),
        timeout,
    )?;
    let Message::Call(ready) = pipe.receive(timeout)? else {
        panic!()
    };
    assert_eq!(ready.method, rpc::READY);
    pipe.send(&Message::success(ready.id.unwrap(), Value::Null), timeout)?;
    let mut slots = BTreeMap::new();
    for round in 0..2 {
        if round == 1 {
            pipe.send(
                &Message::call(
                    Some(10),
                    ACTION_INVOKE,
                    json!({"address":{"slot_id":"privacy","item_id":"privacy"},"action":"privacy"}),
                ),
                timeout,
            )?;
        }
        for _ in 0..32 {
            match pipe.receive(timeout)? {
                Message::Call(call) if call.method == SLOT_UPSERT => {
                    let update: SlotUpdate = serde_json::from_value(call.params)?;
                    slots.insert(update.address, update.content);
                }
                Message::Call(call) if call.method == SLOT_REMOVE => {
                    slots.remove(&serde_json::from_value::<SlotAddress>(call.params)?);
                }
                response => {
                    response.result(10)?;
                }
            }
            if round == 0 && slots.len() == 7 {
                break;
            }
            if round == 1
                && slots.len() == 2
                && slots.values().any(|c| c.title() == "点击显示收入")
                && !serde_json::to_string(&slots.values().collect::<Vec<_>>())?.contains('¥')
            {
                break;
            }
        }
        if round == 0 {
            assert!(slots.keys().any(|k| k.slot_id == "summary"));
            assert_eq!(slots.len(), 7);
        } else {
            assert_eq!(slots.len(), 2);
            assert!(
                slots
                    .keys()
                    .all(|k| matches!(k.slot_id.as_str(), "privacy" | "rest" | "rest_idle"))
            );
            assert!(!serde_json::to_string(&slots.values().collect::<Vec<_>>())?.contains('¥'));
        }
    }
    pipe.send(
        &Message::call(Some(11), rpc::SHUTDOWN, Value::Null),
        timeout,
    )?;
    pipe.receive(timeout)?.result(11)?;
    assert!(child.wait()?.success());
    std::fs::remove_file(dir.join("salary-state.json"))?;
    std::fs::remove_dir(dir)
}
