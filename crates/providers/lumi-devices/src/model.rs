pub use lumi_core::event::{BatteryReading, DeviceKind, DeviceTransport, WirelessDevice};

pub trait DeviceProvider {
    fn scan(&mut self, cancelled: &dyn Fn() -> bool) -> Vec<WirelessDevice>;
}

pub(crate) fn device(
    id: String,
    name: String,
    kind: DeviceKind,
    transport: DeviceTransport,
    battery: Option<BatteryReading>,
) -> WirelessDevice {
    WirelessDevice {
        id, name, kind, transport, online: true, battery,
        left: None, right: None, case: None,
    }
}

pub(crate) fn battery(percent: u8, charging: Option<bool>) -> Option<BatteryReading> {
    (percent <= 100).then_some(BatteryReading { percent, charging })
}
