use std::{
    collections::BTreeMap,
    io,
    time::{Duration, Instant},
};

use serde_json::Value;

use crate::{
    Client, PluginConfig, invalid,
    rpc::{self, Message},
    slots::{ACTION_INVOKE, SLOT_REMOVE, SLOT_UPSERT, SlotAction, SlotAddress, SlotUpdate},
    storage,
};

pub trait DataPlugin {
    fn poll_interval(&self) -> Duration {
        Duration::from_millis(500)
    }

    fn configure(&mut self, config: PluginConfig) -> io::Result<()>;
    fn poll(&mut self, slots: &mut Outputs<'_>) -> io::Result<()>;
    fn action(&mut self, action: SlotAction) -> io::Result<()>;
}

pub fn run(id: &str, mut plugin: impl DataPlugin) -> io::Result<()> {
    let mut client = Client::from_host_args(id)?;
    let directory = client
        .snapshot
        .data_dir
        .clone()
        .ok_or_else(|| invalid("host did not provide a plugin data directory"))?;
    storage::initialize(directory)?;
    let mut revision = client.snapshot.config.revision;
    plugin.configure(client.snapshot.config.clone())?;
    let ready = client.ready()?;
    client.receive(Duration::from_secs(3))?.result(ready)?;
    let mut previous = BTreeMap::new();
    let mut last_poll = Instant::now();
    let mut dirty = true;
    loop {
        if dirty || last_poll.elapsed() >= plugin.poll_interval() {
            last_poll = Instant::now();
            plugin.poll(&mut Outputs {
                client: &mut client,
                previous: &mut previous,
            })?;
            dirty = false;
        }
        let frame = match client.receive(Duration::from_millis(70)) {
            Err(error) if error.kind() == io::ErrorKind::TimedOut => continue,
            frame => frame?,
        };
        let Message::Call(call) = frame else { continue };
        let Some(request) = call.id else { continue };
        let result = match call.method.as_str() {
            rpc::PING => Ok(()),
            rpc::SHUTDOWN => {
                client.reply(request, Value::Null)?;
                return Ok(());
            }
            rpc::CONFIG_APPLY => serde_json::from_value::<PluginConfig>(call.params)
                .map_err(io::Error::from)
                .and_then(|config| {
                    if config.revision > revision {
                        let next = config.revision;
                        plugin.configure(config)?;
                        revision = next;
                        dirty = true;
                    }
                    Ok(())
                }),
            ACTION_INVOKE => serde_json::from_value(call.params)
                .map_err(io::Error::from)
                .and_then(|action| {
                    dirty = true;
                    plugin.action(action)
                }),
            _ => Err(invalid("unknown data plugin method")),
        };
        match result {
            Ok(()) => client.reply(request, Value::Null)?,
            Err(error) => client.reject(request, -32602, &error.to_string())?,
        }
    }
}

pub struct Outputs<'a> {
    client: &'a mut Client,
    previous: &'a mut BTreeMap<SlotAddress, SlotUpdate>,
}

impl Outputs<'_> {
    pub fn replace(&mut self, items: impl IntoIterator<Item = SlotUpdate>) -> io::Result<()> {
        let next: BTreeMap<_, _> = items
            .into_iter()
            .map(|item| (item.address.clone(), item))
            .collect();
        for address in self.previous.keys().filter(|key| !next.contains_key(*key)) {
            self.client
                .notify(SLOT_REMOVE, serde_json::to_value(address)?)?;
        }
        for (address, item) in &next {
            if self.previous.get(address) != Some(item) {
                self.client
                    .notify(SLOT_UPSERT, serde_json::to_value(item)?)?;
            }
        }
        *self.previous = next;
        Ok(())
    }
}

pub fn card(slot: &str, item: impl Into<String>, content: crate::slots::SlotContent) -> SlotUpdate {
    SlotUpdate {
        address: SlotAddress {
            slot_id: slot.into(),
            item_id: item.into(),
        },
        content,
        reaction: None,
    }
}

pub fn preview(text: &str, limit: usize) -> String {
    text.chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .take(limit)
        .collect()
}
