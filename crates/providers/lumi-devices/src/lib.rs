// Monitoring design inspired by xiaotang-daozai and HaloBattery (MIT).
// See THIRD_PARTY_NOTICES.txt.
pub mod bt;
pub mod model;
pub mod receivers;
mod usb_hid;

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use lumi_core::{
    config::Devices,
    event::{LumiEvent, DeviceAlertKind},
};
use model::{BatteryReading, DeviceKind, DeviceTransport, WirelessDevice, device};
use receivers::declarative::Protocols;
use usb_hid::{Hid, enumerate};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SupportedDevice {
    pub name: String,
    pub category: String,
    pub identifier: String,
    pub protocol: String,
}

/// 返回当前内置已适配的蓝牙与 2.4G 外设清单，供设置中心展示。
pub fn supported_devices() -> Vec<SupportedDevice> {
    let mut list = vec![
        SupportedDevice {
            name: "标准蓝牙 / BLE 外设".into(),
            category: "蓝牙通用".into(),
            identifier: "GATT 0x180F / Windows PnP".into(),
            protocol: "系统电量 + BLE 电池服务".into(),
        },
        SupportedDevice {
            name: "Apple AirPods / AirPods Pro / AirPods Max / Beats 系列".into(),
            category: "蓝牙增强".into(),
            identifier: "Apple 蓝牙广播 (0x004C)".into(),
            protocol: "左耳 / 右耳 / 充电盒分项电量".into(),
        },
        SupportedDevice {
            name: "雷蛇 Razer 无线外设（DeathAdder / Viper / Basilisk 等 8K/2.4G）".into(),
            category: "雷蛇 2.4G".into(),
            identifier: "1532:通用".into(),
            protocol: "Razer HID 90B Feature Report".into(),
        },
        SupportedDevice {
            name: "VGN V98Pro V4 系列键盘（2.4G / 有线）".into(),
            category: "VGN / CompX 2.4G".into(),
            identifier: "391D:2A03 等".into(),
            protocol: "VGN HID 0x87 电量查询".into(),
        },
        SupportedDevice {
            name: "DualSense（Haute 4DS 接收器）".into(),
            category: "2.4G 手柄".into(),
            identifier: "054C:0CE6".into(),
            protocol: "Haute 4DS".into(),
        },
        SupportedDevice {
            name: "维咖 NUT108 2.4G 接收器".into(),
            category: "2.4G 键盘".into(),
            identifier: "342D:E554".into(),
            protocol: "仅识别连接".into(),
        },
        SupportedDevice {
            name: "GANSS GS3104T Pro / Sonix 2.4G 键盘接收器".into(),
            category: "2.4G 键盘".into(),
            identifier: "05AC:024F".into(),
            protocol: "仅识别连接".into(),
        },
    ];

    #[cfg(windows)]
    {
        for (vid, pid, name, protocol) in bt::compat::builtin_receivers().entries() {
            let category = match vid {
                0x046D => "罗技 2.4G",
                0x3554 | 0x373B | 0x3710 => "VGN / CompX 2.4G",
                0x03F0 | 0x1038 => "无线耳机 2.4G",
                0x258A | 0x0C45 => "无线键盘 2.4G",
                _ => "其他 2.4G 外设",
            };
            list.push(SupportedDevice {
                name,
                category: category.into(),
                identifier: format!("{vid:04X}:{pid:04X}"),
                protocol: protocol.unwrap_or("仅识别连接").into(),
            });
        }
    }

    for entry in Protocols::builtin().entries {
        let id = format!("{:04X}:{:04X}", entry.vid, entry.pid);
        if !list.iter().any(|item| item.identifier == id) {
            list.push(SupportedDevice {
                name: entry.name,
                category: "声明式 HID 2.4G".into(),
                identifier: id,
                protocol: "HID 电量查询".into(),
            });
        }
    }

    list
}

enum Wake {
    Stop,
    Refresh,
    Update,
}

pub struct DeviceMonitor {
    stop: Arc<AtomicBool>,
    wake: SyncSender<Wake>,
    worker: Option<JoinHandle<()>>,
}

impl DeviceMonitor {
    pub fn start(
        config: &Devices,
        protocol_path: PathBuf,
        publish: impl Fn(LumiEvent) + Send + 'static,
    ) -> std::io::Result<Option<Self>> {
        if !config.enabled {
            return Ok(None);
        }
        let config = config.clone();
        let (wake, queue) = mpsc::sync_channel(16);
        let stop = Arc::new(AtomicBool::new(false));
        let worker = {
            let wake = wake.clone();
            let stop = Arc::clone(&stop);
            thread::Builder::new().name("lumi-devices".into()).spawn(move || {
                run(config, protocol_path, &wake, &queue, &stop, publish);
            })?
        };
        Ok(Some(Self { stop, wake, worker: Some(worker) }))
    }

    pub fn refresh(&self) {
        let _ = self.wake.try_send(Wake::Refresh);
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.wake.try_send(Wake::Stop);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for DeviceMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Default)]
struct Snapshot {
    current: Vec<WirelessDevice>,
    low: HashSet<String>,
    charging: HashMap<String, Option<bool>>,
    full_notified: HashSet<String>,
    usb_had_battery: HashSet<String>,
    initialized: bool,
}

impl Snapshot {
    fn publish(&mut self, mut next: Vec<WirelessDevice>, threshold: u32, send: &impl Fn(LumiEvent)) {
        for device in &mut next {
            if device.transport == DeviceTransport::UsbReceiver {
                if device.battery.is_some() {
                    self.usb_had_battery.insert(device.id.clone());
                } else if self.usb_had_battery.contains(&device.id) {
                    // 2.4G receiver is still plugged in, but the paired peripheral
                    // stopped reporting battery (sleeping or powered off).
                    device.online = false;
                }
            }
        }
        next.sort_unstable_by(|left, right| left.name.cmp(&right.name).then(left.id.cmp(&right.id)));
        if self.current == next && self.initialized {
            return;
        }
        let mut low = HashSet::new();
        let mut next_charging = HashMap::new();
        let mut next_full = HashSet::new();
        for device in &next {
            let previous = self.current.iter().find(|old| old.id == device.id);
            if self.initialized {
                match previous {
                    None if device.online => alert(device, DeviceAlertKind::Connected, send),
                    Some(old) if !old.online && device.online => {
                        alert(device, DeviceAlertKind::Connected, send);
                    }
                    Some(old) if old.online && !device.online => {
                        alert(device, DeviceAlertKind::Offline, send);
                    }
                    _ => {}
                }
            }
            if !device.online {
                if self.low.contains(&device.id) {
                    low.insert(device.id.clone());
                }
                if let Some(prev) = self.charging.get(&device.id) {
                    next_charging.insert(device.id.clone(), *prev);
                }
                continue;
            }
            let now_charging = device.charging_state();
            let prev_charging = self.charging.get(&device.id).copied().flatten();
            let lowest_percent = device.lowest_battery().map(|item| item.percent);
            if self.initialized {
                if prev_charging != Some(true) && now_charging == Some(true) {
                    alert(device, DeviceAlertKind::ChargingStarted { percent: lowest_percent }, send);
                } else if prev_charging == Some(true) && now_charging == Some(false) {
                    alert(device, DeviceAlertKind::ChargingStopped { percent: lowest_percent }, send);
                }
                if now_charging == Some(true)
                    && lowest_percent == Some(100)
                    && !self.full_notified.contains(&device.id)
                {
                    alert(device, DeviceAlertKind::FullyCharged, send);
                }
            }
            if now_charging == Some(true) && lowest_percent == Some(100) {
                next_full.insert(device.id.clone());
            }
            next_charging.insert(device.id.clone(), now_charging);

            let percent = [device.battery, device.left, device.right, device.case]
                .into_iter()
                .flatten()
                .filter(|item| item.charging != Some(true) && u32::from(item.percent) <= threshold)
                .map(|item| item.percent)
                .min();
            if let Some(percent) = percent {
                if !self.low.contains(&device.id) {
                    alert(device, DeviceAlertKind::LowBattery { percent }, send);
                }
                low.insert(device.id.clone());
            }
        }
        for old in &self.current {
            if !next.iter().any(|device| device.id == old.id) {
                self.usb_had_battery.remove(&old.id);
                if old.online {
                    alert(old, DeviceAlertKind::Disconnected, send);
                }
            }
        }
        self.low = low;
        self.charging = next_charging;
        self.full_notified = next_full;
        self.initialized = true;
        self.current = next;
        send(LumiEvent::DeviceUpdated(self.current.clone()));
    }
}

fn alert(device: &WirelessDevice, kind: DeviceAlertKind, send: &impl Fn(LumiEvent)) {
    send(LumiEvent::DeviceAlert { name: device.name.clone(), kind });
}

fn run(
    config: Devices,
    protocol_path: PathBuf,
    wake: &SyncSender<Wake>,
    queue: &mpsc::Receiver<Wake>,
    stop: &AtomicBool,
    publish: impl Fn(LumiEvent),
) {
    let cancelled = || stop.load(Ordering::Acquire);
    if cancelled() {
        return;
    }

    let store = bt::compat::Store::default();
    let bt_wake = wake.clone();
    let bt_service = bt::spawn_with_wake(store.clone(), move || {
        let _ = bt_wake.try_send(Wake::Update);
    });
    let rx_wake = wake.clone();
    let rx_service = bt::spawn_receivers(store, move || {
        let _ = rx_wake.try_send(Wake::Update);
    });

    let protocols = Protocols::load(&protocol_path);
    let interval = Duration::from_secs(u64::from(config.poll_interval_secs.max(30)));
    #[cfg(windows)]
    let (razer_tx, razer_rx) = mpsc::sync_channel::<Option<bt::razer_battery::DeviceSnapshot>>(4);
    #[cfg(windows)]
    let razer_monitor = {
        let razer_wake = wake.clone();
        bt::razer_battery::BatteryMonitor::start(interval, move |snapshot| {
            let _ = razer_tx.try_send(snapshot);
            let _ = razer_wake.try_send(Wake::Update);
        })
    };
    #[cfg(windows)]
    let mut razer_device: Option<bt::razer_battery::DeviceSnapshot> = None;

    #[cfg(windows)]
    let (vgn_tx, vgn_rx) = mpsc::sync_channel::<Option<bt::vgn_battery::VgnDeviceSnapshot>>(4);
    #[cfg(windows)]
    let vgn_monitor = {
        let vgn_wake = wake.clone();
        bt::vgn_battery::VgnBatteryMonitor::start(interval, move |snapshot| {
            let _ = vgn_tx.try_send(snapshot);
            let _ = vgn_wake.try_send(Wake::Update);
        })
    };
    #[cfg(windows)]
    let mut vgn_device: Option<bt::vgn_battery::VgnDeviceSnapshot> = None;

    let mut next_declarative_poll = Instant::now();
    let mut bt_devices: Vec<bt::Device> = Vec::new();
    let mut rx_devices: Vec<bt::Device> = Vec::new();
    let mut declarative_devices: Vec<WirelessDevice> = Vec::new();
    let mut snapshot = Snapshot::default();
    let mut dirty = false;

    while !cancelled() {
        let mut updated = false;
        while let Ok(latest) = bt_service.rx.try_recv() {
            bt_devices = latest;
            updated = true;
        }
        while let Ok(latest) = rx_service.rx.try_recv() {
            rx_devices = latest;
            updated = true;
        }
        #[cfg(windows)]
        while let Ok(latest) = razer_rx.try_recv() {
            razer_device = latest;
            updated = true;
        }
        #[cfg(windows)]
        while let Ok(latest) = vgn_rx.try_recv() {
            vgn_device = latest;
            updated = true;
        }

        let now = Instant::now();
        if !protocols.entries.is_empty() && now >= next_declarative_poll {
            declarative_devices = scan_declarative(&protocols, &cancelled);
            next_declarative_poll = Instant::now() + interval;
            updated = true;
        }

        if updated || dirty {
            dirty = false;
            if !cancelled() {
                let mut merged = merge_devices(&bt_devices, &rx_devices, &declarative_devices, Instant::now());
                #[cfg(windows)]
                if let Some(razer) = razer_device.as_ref() {
                    let item = convert_razer_device(razer);
                    if !merged.iter().any(|existing| existing.id == item.id || existing.name.eq_ignore_ascii_case(&item.name)) {
                        merged.push(item);
                    }
                }
                #[cfg(windows)]
                if let Some(vgn) = vgn_device.as_ref() {
                    let item = convert_vgn_device(vgn);
                    if !merged.iter().any(|existing| existing.id == item.id || existing.name.eq_ignore_ascii_case(&item.name)) {
                        merged.push(item);
                    }
                }
                snapshot.publish(merged, config.low_battery_threshold, &publish);
            }
        }

        let wait_timeout = if protocols.entries.is_empty() {
            Duration::from_secs(2)
        } else {
            next_declarative_poll
                .saturating_duration_since(Instant::now())
                .min(Duration::from_secs(2))
        };
        match queue.recv_timeout(wait_timeout) {
            Ok(Wake::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(Wake::Refresh) => {
                bt_service.trigger_refresh();
                #[cfg(windows)]
                razer_monitor.refresh();
                #[cfg(windows)]
                vgn_monitor.refresh();
                next_declarative_poll = Instant::now();
                dirty = true;
            }
            Ok(Wake::Update) => {
                dirty = true;
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

fn scan_declarative(protocols: &Protocols, cancelled: &dyn Fn() -> bool) -> Vec<WirelessDevice> {
    if protocols.entries.is_empty() {
        return Vec::new();
    }
    let mut found = Vec::new();
    for interface in enumerate(cancelled) {
        if cancelled() {
            break;
        }
        if let Some(protocol) = protocols.entries.iter().find(|entry| entry.matches(&interface))
            && let Some(reading) = Hid::open(&interface, true).and_then(|hid| protocol.read(&hid))
        {
            found.push(device(
                format!("hid:{}", interface.path),
                protocol.name.clone(),
                protocol.kind.device_kind(),
                DeviceTransport::UsbReceiver,
                Some(reading),
            ));
        }
    }
    found
}

fn fresh_reading(reading: &Option<bt::BatteryReading>, now: Instant) -> Option<BatteryReading> {
    let reading = reading.as_ref()?;
    (now.saturating_duration_since(reading.observed) <= bt::FRESH_FOR).then_some(BatteryReading {
        percent: reading.percent,
        charging: reading.charging,
    })
}

fn map_kind(kind: bt::DeviceKind) -> DeviceKind {
    match kind {
        bt::DeviceKind::Mouse | bt::DeviceKind::Trackpad => DeviceKind::Mouse,
        bt::DeviceKind::Keyboard => DeviceKind::Keyboard,
        bt::DeviceKind::Headphones | bt::DeviceKind::Speaker | bt::DeviceKind::Mic => DeviceKind::Headset,
        bt::DeviceKind::Earbuds
        | bt::DeviceKind::EarbudsStem
        | bt::DeviceKind::EarbudsStemTips
        | bt::DeviceKind::OpenEar
        | bt::DeviceKind::Bone
        | bt::DeviceKind::HearingAid => DeviceKind::Earbuds,
        bt::DeviceKind::Gamepad | bt::DeviceKind::JoyCon => DeviceKind::Controller,
        _ => DeviceKind::Unknown,
    }
}

fn convert_device(source: &bt::Device, now: Instant) -> WirelessDevice {
    let transport = if source.id.starts_with("usb:") {
        DeviceTransport::UsbReceiver
    } else if source
        .reading
        .as_ref()
        .is_some_and(|r| r.source == bt::BatterySource::Gatt)
    {
        DeviceTransport::BluetoothLe
    } else {
        DeviceTransport::Bluetooth
    };

    let (left, right, case, headset) = if let Some(airpods) = &source.airpods {
        (
            fresh_reading(&airpods.left, now),
            fresh_reading(&airpods.right, now),
            fresh_reading(&airpods.case, now),
            fresh_reading(&airpods.headset, now),
        )
    } else {
        (None, None, None, None)
    };

    let battery = if left.is_some() || right.is_some() {
        None
    } else {
        headset.or_else(|| fresh_reading(&source.reading, now))
    };

    WirelessDevice {
        id: source.id.clone(),
        name: source.name.clone(),
        kind: map_kind(source.icon_kind()),
        transport,
        online: source.connected,
        battery,
        left,
        right,
        case,
    }
}

#[cfg(windows)]
fn convert_razer_device(snapshot: &bt::razer_battery::DeviceSnapshot) -> WirelessDevice {
    let lower = snapshot.name.to_ascii_lowercase();
    let kind = if lower.contains("keyboard") || lower.contains("blackwidow") || lower.contains("huntsman") || lower.contains("deathstalker") {
        DeviceKind::Keyboard
    } else if lower.contains("headset") || lower.contains("blackshark") || lower.contains("barracuda") || lower.contains("kraken") {
        DeviceKind::Headset
    } else if lower.contains("controller") || lower.contains("wolverine") {
        DeviceKind::Controller
    } else {
        DeviceKind::Mouse
    };
    WirelessDevice {
        id: snapshot.id.clone(),
        name: snapshot.name.clone(),
        kind,
        transport: DeviceTransport::UsbReceiver,
        online: !snapshot.state.is_sleeping,
        battery: Some(BatteryReading {
            percent: snapshot.state.level,
            charging: Some(snapshot.state.is_charging),
        }),
        left: None,
        right: None,
        case: None,
    }
}

#[cfg(windows)]
fn convert_vgn_device(snapshot: &bt::vgn_battery::VgnDeviceSnapshot) -> WirelessDevice {
    WirelessDevice {
        id: snapshot.id.clone(),
        name: snapshot.name.clone(),
        kind: DeviceKind::Keyboard,
        transport: DeviceTransport::UsbReceiver,
        online: !snapshot.state.is_sleeping,
        battery: Some(BatteryReading {
            percent: snapshot.state.level,
            charging: Some(snapshot.state.is_charging),
        }),
        left: None,
        right: None,
        case: None,
    }
}

fn merge_devices(
    bt_devices: &[bt::Device],
    rx_devices: &[bt::Device],
    declarative: &[WirelessDevice],
    now: Instant,
) -> Vec<WirelessDevice> {
    let mut merged = Vec::with_capacity(bt_devices.len() + rx_devices.len() + declarative.len());
    for item in bt_devices {
        merged.push(convert_device(item, now));
    }
    for item in rx_devices {
        merged.push(convert_device(item, now));
    }
    for item in declarative {
        if !merged.iter().any(|existing| existing.name.eq_ignore_ascii_case(&item.name)) {
            merged.push(item.clone());
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_airpods_and_usb_receiver_devices_to_wireless_device() {
        let now = Instant::now();
        let airpods = bt::Device {
            id: "mac:AABBCCDDEEFF".into(),
            name: "AirPods Pro".into(),
            kind: bt::DeviceKind::EarbudsStemTips,
            connected: true,
            airpods_supported: true,
            airpods: Some(bt::AirPodsBattery {
                left: Some(bt::BatteryReading {
                    percent: 85,
                    source: bt::BatterySource::AirPods,
                    observed: now,
                    value_since: now,
                    charging: Some(false),
                    approximate: false,
                }),
                right: Some(bt::BatteryReading {
                    percent: 90,
                    source: bt::BatterySource::AirPods,
                    observed: now,
                    value_since: now,
                    charging: Some(false),
                    approximate: false,
                }),
                case: Some(bt::BatteryReading {
                    percent: 60,
                    source: bt::BatterySource::AirPods,
                    observed: now,
                    value_since: now,
                    charging: Some(true),
                    approximate: false,
                }),
                headset: None,
            }),
            ..Default::default()
        };
        let converted = convert_device(&airpods, now);
        assert_eq!(converted.kind, DeviceKind::Earbuds);
        assert_eq!(converted.transport, DeviceTransport::Bluetooth);
        assert_eq!(converted.battery, None);
        assert_eq!(converted.left, Some(BatteryReading { percent: 85, charging: Some(false) }));
        assert_eq!(converted.right, Some(BatteryReading { percent: 90, charging: Some(false) }));
        assert_eq!(converted.case, Some(BatteryReading { percent: 60, charging: Some(true) }));

        let usb = bt::Device {
            id: r"usb:USB\VID_046D&PID_C547\1".into(),
            name: "罗技 LIGHTSPEED 接收器".into(),
            kind: bt::DeviceKind::Receiver24G,
            connected: true,
            battery: Some(72),
            reading: Some(bt::BatteryReading {
                percent: 72,
                source: bt::BatterySource::UsbReceiver,
                observed: now,
                value_since: now,
                charging: Some(false),
                approximate: false,
            }),
            ..Default::default()
        };
        let converted_usb = convert_device(&usb, now);
        assert_eq!(converted_usb.transport, DeviceTransport::UsbReceiver);
        assert_eq!(converted_usb.battery, Some(BatteryReading { percent: 72, charging: Some(false) }));
    }

    #[test]
    fn snapshot_emits_offline_and_charging_alerts_on_transitions() {
        use std::cell::RefCell;

        let events = RefCell::new(Vec::new());
        let publish = |event: LumiEvent| {
            if let LumiEvent::DeviceAlert { name, kind } = event {
                events.borrow_mut().push((name, kind));
            }
        };
        let mut snapshot = Snapshot::default();
        let make_mouse = |online: bool, battery: Option<(u8, Option<bool>)>| WirelessDevice {
            id: r"usb:USB\VID_046D&PID_C547\1".into(),
            name: "GPW Mouse".into(),
            kind: DeviceKind::Mouse,
            transport: DeviceTransport::UsbReceiver,
            online,
            battery: battery.map(|(percent, charging)| BatteryReading { percent, charging }),
            left: None,
            right: None,
            case: None,
        };

        // Initial publish does not emit connection/charging alerts.
        snapshot.publish(vec![make_mouse(true, Some((60, Some(false))))], 20, &publish);
        assert!(events.borrow().is_empty());

        // Start charging -> ChargingStarted.
        snapshot.publish(vec![make_mouse(true, Some((60, Some(true))))], 20, &publish);
        assert_eq!(
            events.borrow_mut().drain(..).collect::<Vec<_>>(),
            vec![("GPW Mouse".into(), DeviceAlertKind::ChargingStarted { percent: Some(60) })]
        );

        // Reach 100% while charging -> FullyCharged (only once).
        snapshot.publish(vec![make_mouse(true, Some((100, Some(true))))], 20, &publish);
        snapshot.publish(vec![make_mouse(true, Some((100, Some(true))))], 20, &publish);
        assert_eq!(
            events.borrow_mut().drain(..).collect::<Vec<_>>(),
            vec![("GPW Mouse".into(), DeviceAlertKind::FullyCharged)]
        );

        // Unplug charger -> ChargingStopped.
        snapshot.publish(vec![make_mouse(true, Some((100, Some(false))))], 20, &publish);
        assert_eq!(
            events.borrow_mut().drain(..).collect::<Vec<_>>(),
            vec![("GPW Mouse".into(), DeviceAlertKind::ChargingStopped { percent: Some(100) })]
        );

        // 2.4G mouse sleeps (battery reading expires while receiver stays plugged in) -> marked offline + Offline alert.
        snapshot.publish(vec![make_mouse(true, None)], 20, &publish);
        assert!(!snapshot.current[0].online);
        assert_eq!(
            events.borrow_mut().drain(..).collect::<Vec<_>>(),
            vec![("GPW Mouse".into(), DeviceAlertKind::Offline)]
        );

        // Mouse wakes up -> online + Connected alert.
        snapshot.publish(vec![make_mouse(true, Some((95, Some(false))))], 20, &publish);
        assert!(snapshot.current[0].online);
        assert_eq!(
            events.borrow_mut().drain(..).collect::<Vec<_>>(),
            vec![("GPW Mouse".into(), DeviceAlertKind::Connected)]
        );
    }
}
