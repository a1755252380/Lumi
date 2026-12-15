use core::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize};

pub const CLSID_U128: u128 = 0x4a7c24be_66ca_4b51_96e6_40da706fa906;
pub const MAGIC: u32 = 0x4154_5032;
/// The island is subscribed but has not identified the taskbar.
#[allow(dead_code)]
pub const ATTACHED: u32 = 4;
/// The callback identified a taskbar element on this connection.
#[allow(dead_code)]
pub const READY: u32 = 1;
/// 本轮所有受管背景均已在 XAML 线程读回确认。保留原有槽位和读取回执。
pub const VERIFIED: u32 = 5;
pub const FAILED: u32 = 2;
pub const CLOSED: u32 = 3;
pub const CAPACITY: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Mode {
    Normal,
    Clear,
    Blur,
    AcrylicDark,
    AcrylicLight,
}

impl Mode {
    #[allow(dead_code)]
    pub fn encode(self, sequence: u32) -> u64 {
        (u64::from(sequence) << 8) | self as u64
    }

    pub fn decode(value: u64) -> Option<Self> {
        if value >> 8 == 0 || value >> 40 != 0 {
            return None;
        }
        match value as u8 {
            0 => Some(Self::Normal),
            1 => Some(Self::Clear),
            2 => Some(Self::Blur),
            3 => Some(Self::AcrylicDark),
            4 => Some(Self::AcrylicLight),
            _ => None,
        }
    }

    #[allow(dead_code)]
    pub fn opacity(self, border: bool) -> Option<f64> {
        match (self, border) {
            (Self::Normal, _) => None,
            (Self::Clear, _) => Some(0.0),
            // Hide the opaque Win11 XAML fill in Blur/Acrylic too so SWCA's real
            // blur/acrylic backdrop shines cleanly through without double-layering.
            (Self::Blur | Self::AcrylicDark | Self::AcrylicLight, false) => Some(0.0),
            (_, true) => Some(0.20),
        }
    }
}

#[repr(C)]
pub struct Slot {
    pub window: AtomicUsize,
    pub request: AtomicU64,
    pub reply: AtomicU64,
}

#[repr(C)]
pub struct Page {
    pub magic: AtomicU32,
    pub owner: AtomicU32,
    pub target: AtomicU32,
    pub status: AtomicU32,
    pub slots: [Slot; CAPACITY],
}

pub fn object_name(token: &[u16], kind: u16) -> Option<[u16; 54]> {
    const PREFIX: &[u8] = b"Local\\Lumi.Tap.";
    if token.len() != 32
        || !token
            .iter()
            .all(|&c| c < 128 && (c as u8).is_ascii_hexdigit())
    {
        return None;
    }
    let mut name = [0; 54];
    for (output, &byte) in name.iter_mut().zip(PREFIX) {
        *output = u16::from(byte);
    }
    let start = PREFIX.len();
    name[start..start + 32].copy_from_slice(token);
    name[start + 32] = kind;
    Some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_versioned_by_sequence_and_strictly_decoded() {
        for mode in [
            Mode::Normal,
            Mode::Clear,
            Mode::Blur,
            Mode::AcrylicDark,
            Mode::AcrylicLight,
        ] {
            assert_eq!(Mode::decode(mode.encode(u32::MAX)), Some(mode));
        }
        assert_eq!(Mode::decode(0), None);
        assert_eq!(Mode::decode(0x1ff), None);
        assert_eq!(Mode::decode(1 << 41), None);
    }

    #[test]
    fn normal_restores_and_clear_hides_only_the_selected_decoration() {
        assert_eq!(Mode::Normal.opacity(false), None);
        assert_eq!(Mode::Clear.opacity(true), Some(0.0));
        assert_eq!(Mode::Blur.opacity(false), Some(0.0));
        assert_eq!(Mode::AcrylicDark.opacity(false), Some(0.0));
        assert_eq!(Mode::AcrylicLight.opacity(true), Some(0.20));
    }
}
