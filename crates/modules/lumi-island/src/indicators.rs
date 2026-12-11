use std::{
    mem::size_of,
    time::{Duration, Instant},
};

use lumi_core::event::{LumiEvent, SystemIndicatorEvent};
use windows::Win32::{
    Foundation::{HWND, LPARAM, RPC_E_CHANGED_MODE, WPARAM},
    Media::Audio::{
        Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender,
    },
    System::{
        Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize,
        },
        Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
    },
    UI::{
        Input::{
            Ime::{IME_CMODE_NATIVE, ImmGetDefaultIMEWnd},
            KeyboardAndMouse::{GetKeyState, GetKeyboardLayout, VK_CAPITAL},
        },
        WindowsAndMessaging::{
            GUITHREADINFO, GetGUIThreadInfo, GetWindowThreadProcessId, MSG, PM_NOREMOVE,
            PeekMessageW, SMTO_ABORTIFHUNG, SMTO_BLOCK, SMTO_ERRORONEXIT, SendMessageTimeoutW,
            WM_IME_CONTROL,
        },
    },
};
use windows::core::Result;

pub(crate) const SAMPLE_INTERVAL: Duration = Duration::from_millis(125);
const POWER_AND_ENDPOINT_INTERVAL: Duration = Duration::from_secs(1);
const IMC_GETCONVERSIONMODE: usize = 0x0001;
const IMC_GETOPENSTATUS: usize = 0x0005;
const LANG_CHINESE: usize = 0x04;
const PRIMARY_LANG_MASK: usize = 0x03ff;

/// Deduplicates samples and limits the delivery rate independently for each indicator.
pub struct IndicatorThrottle {
    interval: Duration,
    emitted: [Option<(SystemIndicatorEvent, Instant)>; 4],
}

impl IndicatorThrottle {
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            emitted: [const { None }; 4],
        }
    }

    /// Returns a changed sample when its indicator can emit. Feed it the latest value
    /// on each poll so a change suppressed by the interval can be emitted later.
    pub fn update(
        &mut self,
        event: SystemIndicatorEvent,
        now: Instant,
    ) -> Option<SystemIndicatorEvent> {
        let slot = &mut self.emitted[match event {
            SystemIndicatorEvent::CapsLock(_) => 0,
            SystemIndicatorEvent::ImeChinese(_) => 1,
            SystemIndicatorEvent::Volume { .. } => 2,
            SystemIndicatorEvent::Power { .. } => 3,
        }];
        if let Some((previous, last)) = slot
            && (*previous == event || now.saturating_duration_since(*last) < self.interval)
        {
            return None;
        }
        *slot = Some((event.clone(), now));
        Some(event)
    }
}

/// Samples system indicators on the thread that owns it. Call [Self::poll]
/// from a timer, or use [crate::SmtcMonitor::with_indicators] for automatic polling.
pub struct IndicatorMonitor {
    throttle: IndicatorThrottle,
    last_refresh: Option<Instant>,
    volume: Option<VolumeSampler>,
}

impl Default for IndicatorMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl IndicatorMonitor {
    pub fn new() -> Self {
        Self {
            throttle: IndicatorThrottle::new(Duration::from_millis(200)),
            last_refresh: None,
            volume: VolumeSampler::new().ok(),
        }
    }

    /// Emits the first available value and subsequent changes for each indicator.
    /// A foreground window that cannot answer an IME query leaves the previous value intact.
    pub fn poll(&mut self, mut callback: impl FnMut(LumiEvent)) {
        let now = Instant::now();
        let refresh = self
            .last_refresh
            .is_none_or(|last| now.duration_since(last) >= POWER_AND_ENDPOINT_INTERVAL);
        if refresh {
            self.last_refresh = Some(now);
            if let Some(volume) = &mut self.volume {
                volume.refresh_endpoint();
            }
        }
        let samples = [
            Some(SystemIndicatorEvent::CapsLock(caps_lock())),
            ime_chinese().map(SystemIndicatorEvent::ImeChinese),
            self.volume.as_mut().and_then(VolumeSampler::sample),
            if refresh { power() } else { None },
        ];
        for sample in samples.into_iter().flatten() {
            if let Some(event) = self.throttle.update(sample, now) {
                callback(LumiEvent::SystemIndicator(event));
            }
        }
    }
}

fn caps_lock() -> bool {
    // GetKeyState samples the synchronized input state of this message queue.
    unsafe {
        let mut message = MSG::default();
        let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
        GetKeyState(i32::from(VK_CAPITAL.0)) & 1 != 0
    }
}

fn ime_chinese() -> Option<bool> {
    let mut gui = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetGUIThreadInfo(0, &mut gui) }.ok()?;
    let focus = if gui.hwndFocus.is_invalid() {
        gui.hwndActive
    } else {
        gui.hwndFocus
    };
    if focus.is_invalid() {
        return None;
    }
    let thread = unsafe { GetWindowThreadProcessId(focus, None) };
    if thread == 0 {
        return None;
    }
    let layout = unsafe { GetKeyboardLayout(thread) }.0 as usize;
    if layout == 0 {
        return None;
    }
    if layout & PRIMARY_LANG_MASK != LANG_CHINESE {
        return Some(false);
    }

    let ime = unsafe { ImmGetDefaultIMEWnd(focus) };
    if ime.is_invalid() {
        return Some(false);
    }
    if ime_query(ime, IMC_GETOPENSTATUS)? == 0 {
        return Some(false);
    }
    Some(ime_query(ime, IMC_GETCONVERSIONMODE)? & IME_CMODE_NATIVE.0 as usize != 0)
}

fn ime_query(ime: HWND, command: usize) -> Option<usize> {
    let mut value = 0;
    let result = unsafe {
        SendMessageTimeoutW(
            ime,
            WM_IME_CONTROL,
            WPARAM(command),
            LPARAM(0),
            SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
            25,
            Some(&mut value),
        )
    };
    (result.0 != 0).then_some(value)
}

fn power() -> Option<SystemIndicatorEvent> {
    let mut status = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut status) }.ok()?;
    let on_ac = match status.ACLineStatus {
        0 => false,
        1 => true,
        _ => return None,
    };
    let battery_percent = (status.BatteryLifePercent <= 100).then_some(status.BatteryLifePercent);
    Some(SystemIndicatorEvent::Power {
        on_ac,
        battery_percent,
    })
}

struct VolumeSampler {
    enumerator: IMMDeviceEnumerator,
    endpoint: Option<(String, IAudioEndpointVolume)>,
    _com: VolumeApartment,
}

struct VolumeApartment(bool);

impl Drop for VolumeApartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

impl VolumeSampler {
    fn new() -> Result<Self> {
        let status = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let owns_com = status != RPC_E_CHANGED_MODE;
        if owns_com {
            status.ok()?;
        }
        let com = VolumeApartment(owns_com);
        let enumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)? };
        Ok(Self {
            enumerator,
            endpoint: None,
            _com: com,
        })
    }

    fn refresh_endpoint(&mut self) {
        if self.update_endpoint().is_err() {
            self.endpoint = None;
        }
    }

    fn update_endpoint(&mut self) -> Result<()> {
        let device = unsafe { self.enumerator.GetDefaultAudioEndpoint(eRender, eConsole)? };
        let allocated_id = unsafe { device.GetId()? };
        let id = unsafe { allocated_id.to_string() };
        unsafe { CoTaskMemFree(Some(allocated_id.0.cast())) };
        let id = id?;
        if self
            .endpoint
            .as_ref()
            .is_none_or(|(current, _)| *current != id)
        {
            let volume = unsafe { device.Activate(CLSCTX_INPROC_SERVER, None)? };
            self.endpoint = Some((id, volume));
        }
        Ok(())
    }

    fn sample(&mut self) -> Option<SystemIndicatorEvent> {
        let (_, volume) = self.endpoint.as_ref()?;
        let (level, muted) = unsafe { (volume.GetMasterVolumeLevelScalar(), volume.GetMute()) };
        match (level, muted) {
            (Ok(level), Ok(muted)) => Some(SystemIndicatorEvent::Volume {
                level,
                muted: muted.as_bool(),
            }),
            _ => {
                self.endpoint = None;
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deduplicates_per_indicator_and_delivers_latest_value_after_interval() {
        let mut throttle = IndicatorThrottle::new(Duration::from_millis(200));
        let now = Instant::now();
        let later = now + Duration::from_millis(250);
        let quiet = SystemIndicatorEvent::Volume {
            level: 0.25,
            muted: false,
        };
        let loud = SystemIndicatorEvent::Volume {
            level: 0.75,
            muted: false,
        };

        assert_eq!(throttle.update(quiet.clone(), now), Some(quiet.clone()));
        assert_eq!(throttle.update(quiet, later), None);
        assert_eq!(
            throttle.update(loud.clone(), now + Duration::from_millis(100)),
            None
        );
        let caps = SystemIndicatorEvent::CapsLock(true);
        assert_eq!(throttle.update(caps.clone(), now), Some(caps));
        let ime = SystemIndicatorEvent::ImeChinese(false);
        assert_eq!(throttle.update(ime.clone(), now), Some(ime));
        assert_eq!(throttle.update(loud.clone(), later), Some(loud.clone()));
        assert_eq!(throttle.update(loud, later), None);
    }
}
