// Declarative HID support inspired by HaloBattery (MIT). See THIRD_PARTY_NOTICES.txt.
use std::{path::Path, sync::Arc};

use serde::Deserialize;

use crate::{
    model::{BatteryReading, DeviceKind, battery},
    usb_hid::{Hid, Interface},
};

const BUILTIN: &str = include_str!("../../../../../assets/protocols/hid_devices.toml");

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Protocols {
    #[serde(rename = "Device")]
    pub entries: Vec<Protocol>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
pub struct Protocol {
    pub name: String,
    pub kind: Kind,
    #[serde(rename = "VID")]
    pub vid: u16,
    #[serde(rename = "PID")]
    pub pid: u16,
    pub usage_page: u16,
    pub usage: u16,
    pub query_bytes: Vec<u8>,
    pub response_prefix: Vec<u8>,
    pub battery_byte_offset: usize,
    pub charging_byte_offset: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Mouse,
    Keyboard,
    Headset,
    Controller,
}

impl Kind {
    pub fn device_kind(&self) -> DeviceKind {
        match self {
            Self::Mouse => DeviceKind::Mouse,
            Self::Keyboard => DeviceKind::Keyboard,
            Self::Headset => DeviceKind::Headset,
            Self::Controller => DeviceKind::Controller,
        }
    }
}

impl Protocols {
    pub(crate) fn builtin() -> Self {
        toml::from_str(BUILTIN).expect("valid built-in HID table")
    }

    pub(crate) fn load(path: &Path) -> Arc<Self> {
        let parsed = match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).inspect_err(|err| eprintln!("Invalid HID protocol table: {err}")).ok(),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) => {
                eprintln!("Unable to read the HID protocol table: {err}");
                None
            }
        };
        Arc::new(parsed.unwrap_or_else(Self::builtin))
    }
}

impl Protocol {
    pub(crate) fn matches(&self, interface: &Interface) -> bool {
        self.usage_page >= 0xff00
            && !self.query_bytes.is_empty()
            && !self.response_prefix.is_empty()
            && self.vid == interface.vid && self.pid == interface.pid
            && self.usage_page == interface.page && self.usage == interface.usage
    }

    pub fn parse(&self, report: &[u8]) -> Option<BatteryReading> {
        if self.response_prefix.is_empty() || !report.starts_with(&self.response_prefix) {
            return None;
        }
        let charging = match self.charging_byte_offset {
            None => None,
            Some(offset) => match *report.get(offset)? {
                0 => Some(false),
                1 => Some(true),
                _ => return None,
            },
        };
        battery(*report.get(self.battery_byte_offset)?, charging)
    }

    pub(crate) fn read(&self, hid: &Hid) -> Option<BatteryReading> {
        hid.write(&self.query_bytes)?;
        self.parse(&hid.read(120)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_builtin_table_and_validates_echo_and_offsets() {
        let protocols: Protocols = toml::from_str(BUILTIN).unwrap();
        let protocol = &protocols.entries[0];
        assert_eq!(protocol.vid, 0x03f0);
        let mut report = [6, 255, 187, 2, 0, 0, 0, 48];
        assert_eq!(protocol.parse(&report), battery(48, None));
        assert_eq!(protocol.parse(&report[..7]), None);
        report[3] = 3;
        assert_eq!(protocol.parse(&report), None);
        report[3] = 2;
        report[7] = 250;
        assert_eq!(protocol.parse(&report), None);
    }
}
