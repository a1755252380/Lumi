use std::{
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

use crate::shell;
use windows::core::{PCWSTR, implement};
use lumi_audio::{AudioEndpoint, cycle_default, list_endpoints, set_mute, set_volume};
use lumi_core::{config::Audio, event::AudioFlow};
use windows::Win32::{
    Foundation::{FILETIME, HWND, LPARAM, POINT, WPARAM},
    Media::Audio::{AUDIO_VOLUME_NOTIFICATION_DATA, IMMDeviceEnumerator, MMDeviceEnumerator, Endpoints::{IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl}},
    UI::WindowsAndMessaging::PostMessageW,
    NetworkManagement::IpHelper::{
        FreeMibTable, GetIfTable2, IF_TYPE_SOFTWARE_LOOPBACK, MIB_IF_TABLE2,
    },
    System::{
        Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
        SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::GetSystemTimes,
    },
};


pub(crate) struct VolumeMonitor {
    pub id: String,
    endpoint: IAudioEndpointVolume,
    callback: IAudioEndpointVolumeCallback,
}

impl VolumeMonitor {
    pub fn new(id: &str, host: HWND, message: u32) -> windows::core::Result<Self> {
        let wide_id = shell::wide(id);
        let callback: IAudioEndpointVolumeCallback = VolumeNotice { host: host.0 as usize, message }.into();
        unsafe {
            let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)?;
            let endpoint: IAudioEndpointVolume = enumerator.GetDevice(PCWSTR(wide_id.as_ptr()))?
                .Activate(CLSCTX_INPROC_SERVER, None)?;
            endpoint.RegisterControlChangeNotify(&callback)?;
            Ok(Self { id: id.to_owned(), endpoint, callback })
        }
    }

    pub fn current(&self) -> windows::core::Result<(f32, bool)> {
        unsafe { Ok((self.endpoint.GetMasterVolumeLevelScalar()?, self.endpoint.GetMute()?.as_bool())) }
    }
}

impl Drop for VolumeMonitor {
    fn drop(&mut self) {
        let _ = unsafe { self.endpoint.UnregisterControlChangeNotify(&self.callback) };
    }
}

#[implement(IAudioEndpointVolumeCallback)]
struct VolumeNotice {
    host: usize,
    message: u32,
}

impl IAudioEndpointVolumeCallback_Impl for VolumeNotice_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows::core::Result<()> {
        let _ = unsafe { PostMessageW(HWND(self.host as *mut _), self.message, WPARAM(0), LPARAM(0)) };
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct Widgets {
    pub audio: Option<AudioEndpoint>,
    pub bars: [f32; 12],
    pub perf: Perf,
}

impl Widgets {
    pub fn refresh_audio(&mut self, config: &Audio) -> bool {
        let Ok(devices) = list_endpoints(AudioFlow::Render, config) else {
            return false;
        };
        let audio = devices.into_iter().find(|device| device.is_default);
        let changed = self.audio != audio;
        self.audio = audio;
        changed
    }

    pub fn update_volume(&mut self, volume: f32, muted: bool) -> bool {
        let Some(device) = &mut self.audio else {
            return false;
        };
        let changed = device.volume != volume || device.muted != muted;
        device.volume = volume;
        device.muted = muted;
        changed
    }

    pub fn click_audio(&mut self, config: &Audio) {
        if cycle_default(AudioFlow::Render, config)
            .ok()
            .flatten()
            .is_none()
            && let Some(device) = &self.audio
        {
            let _ = set_mute(&device.id, !device.muted);
        }
        self.refresh_audio(config);
    }

    pub fn wheel_audio(&mut self, config: &Audio, delta: i16) {
        if let Some(device) = &self.audio {
            let target = (device.volume + f32::from(delta) / 120.0 * 0.04).clamp(0.0, 1.0);
            let _ = set_volume(&device.id, target);
        }
        self.refresh_audio(config);
    }

    pub fn set_spectrum(&mut self, bars: Option<[f32; 64]>) -> bool {
        let next = bars.map_or([0.0; 12], |bars| {
            std::array::from_fn(|index| {
                let start = index * bars.len() / 12;
                let end = (index + 1) * bars.len() / 12;
                bars[start..end].iter().copied().fold(0.0_f32, f32::max)
            })
        });
        let changed = next != self.bars;
        self.bars = next;
        changed
    }
}

pub(crate) fn folder_base(path: Option<&str>) -> Option<PathBuf> {
    path.map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
}

pub(crate) fn open_stack(owner: HWND, point: POINT, folder: &Path) {
    let mut items: Vec<_> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .take(24)
        .map(|entry| {
            (
                entry.file_name().to_string_lossy().replace('&', "&&"),
                entry.path(),
            )
        })
        .collect();
    items.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    let mut menu = vec![(1, "打开文件夹")];
    menu.extend(
        items
            .iter()
            .enumerate()
            .map(|(i, (name, _))| (i + 2, name.as_str())),
    );
    let id = shell::menu(owner, point, &menu);
    if id == 1 {
        shell::launch(owner, &folder.to_string_lossy());
    } else if let Some((_, path)) = id
        .checked_sub(2)
        .and_then(|index| items.get(index as usize))
    {
        shell::launch(owner, &path.to_string_lossy());
    }
}

#[derive(Default)]
pub(crate) struct Perf {
    last: Option<Sample>,
    pub label: String,
}

struct Sample {
    time: Instant,
    cpu: Option<(u64, u64)>,
    bytes: Option<u64>,
}

impl Perf {
    pub fn reset(&mut self) {
        self.last = None;
        self.label.clear();
    }

    pub fn sample(&mut self, now: Instant) -> bool {
        let sample = Sample {
            time: now,
            cpu: cpu(),
            bytes: network(),
        };
        let mut memory = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        let memory = unsafe { GlobalMemoryStatusEx(&mut memory) }
            .ok()
            .map(|_| memory.dwMemoryLoad);
        let cpu = self.last.as_ref().and_then(|last| {
            let ((idle, total), (last_idle, last_total)) = sample.cpu.zip(last.cpu)?;
            let total = total.checked_sub(last_total)?;
            if total == 0 {
                return None;
            }
            Some(
                (1.0 - idle.saturating_sub(last_idle) as f64 / total as f64).clamp(0.0, 1.0)
                    * 100.0,
            )
        });
        let speed = self.last.as_ref().and_then(|last| {
            let (bytes, previous) = sample.bytes.zip(last.bytes)?;
            let seconds = now.saturating_duration_since(last.time).as_secs_f64();
            (seconds > 0.0).then(|| bytes.saturating_sub(previous) as f64 / seconds)
        });
        self.last = Some(sample);
        let cpu = cpu.map_or("–".to_owned(), |value| format!("{value:.0}%"));
        let ram = memory.map_or("–".to_owned(), |value| format!("{value}%"));
        let speed = speed.map_or("–".to_owned(), |value| {
            if value >= 1024.0 * 1024.0 {
                format!("{:.1} MB/s", value / (1024.0 * 1024.0))
            } else {
                format!("{:.0} KB/s", value / 1024.0)
            }
        });
        let label = format!("CPU {cpu}   RAM {ram}   {speed}");
        let changed = label != self.label;
        self.label = label;
        changed
    }
}

fn cpu() -> Option<(u64, u64)> {
    let (mut idle, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    let ticks =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    Some((ticks(idle), ticks(kernel).saturating_add(ticks(user))))
}

fn network() -> Option<u64> {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    unsafe {
        if GetIfTable2(&mut table).0 != 0 || table.is_null() {
            return None;
        }
        let count = (*table).NumEntries as usize;
        let rows = std::slice::from_raw_parts(std::ptr::addr_of!((*table).Table).cast(), count);
        let total = rows
            .iter()
            .filter(
                |row: &&windows::Win32::NetworkManagement::IpHelper::MIB_IF_ROW2| {
                    row.Type != IF_TYPE_SOFTWARE_LOOPBACK && row.OperStatus.0 == 1
                },
            )
            .fold(0u64, |sum, row| {
                sum.saturating_add(row.InOctets)
                    .saturating_add(row.OutOctets)
            });
        FreeMibTable(table.cast());
        Some(total)
    }
}
