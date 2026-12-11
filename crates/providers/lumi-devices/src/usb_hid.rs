#![allow(dead_code)]
// HID scanning inspired by xiaotang-daozai (MIT). See THIRD_PARTY_NOTICES.txt.
use std::mem::{size_of, size_of_val};

use windows::{
    Win32::{
        Devices::{
            DeviceAndDriverInstallation::{
                DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, HDEVINFO, SP_DEVICE_INTERFACE_DATA,
                SP_DEVICE_INTERFACE_DETAIL_DATA_W, SetupDiDestroyDeviceInfoList,
                SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
            },
            HumanInterfaceDevice::{
                HIDP_CAPS, HidD_FreePreparsedData, HidD_GetFeature, HidD_GetHidGuid,
                HidD_GetPreparsedData, HidD_GetProductString, HidD_SetFeature, HidP_GetCaps,
            },
        },
        Foundation::{CloseHandle, ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, HANDLE, HWND},
        Storage::FileSystem::{
            CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
            ReadFile, WriteFile,
        },
        System::{
            IO::{CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED},
            Threading::CreateEventW,
        },
    },
    core::PCWSTR,
};

pub(crate) struct DeviceInfoSet(pub HDEVINFO);

impl Drop for DeviceInfoSet {
    fn drop(&mut self) {
        let _ = unsafe { SetupDiDestroyDeviceInfoList(self.0) };
    }
}

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub(crate) struct Interface {
    pub path: String,
    pub vid: u16,
    pub pid: u16,
    pub page: u16,
    pub usage: u16,
    pub name: String,
    caps: HIDP_CAPS,
}

impl Interface {
    pub fn same_receiver(&self, other: &Self) -> bool {
        fn key(path: &str) -> (&str, &str) {
            if let Some((prefix, suffix)) = path.split_once("&col")
                && let Some((_, parent)) = suffix.split_once('#')
            {
                return (prefix, parent);
            }
            (path, "")
        }
        key(&self.path) == key(&other.path)
    }
}

fn handle(path: &str, access: u32) -> Option<Handle> {
    let wide: Vec<_> = path.encode_utf16().chain([0]).collect();
    unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()), access, FILE_SHARE_READ | FILE_SHARE_WRITE, None,
            OPEN_EXISTING, FILE_FLAG_OVERLAPPED, HANDLE::default(),
        )
    }.ok().map(Handle)
}

fn ids(path: &str) -> Option<(u16, u16)> {
    let vid = path.split_once("vid_")?.1.get(..4)?;
    let pid = path.split_once("pid_")?.1.get(..4)?;
    Some((u16::from_str_radix(vid, 16).ok()?, u16::from_str_radix(pid, 16).ok()?))
}

pub(crate) fn enumerate(cancelled: &dyn Fn() -> bool) -> Vec<Interface> {
    let guid = unsafe { HidD_GetHidGuid() };
    let Ok(set) = (unsafe {
        SetupDiGetClassDevsW(Some(&guid), PCWSTR::null(), HWND::default(), DIGCF_PRESENT | DIGCF_DEVICEINTERFACE)
    }) else {
        return Vec::new();
    };
    let set = DeviceInfoSet(set);
    let mut interfaces = Vec::new();
    for index in 0.. {
        if cancelled() {
            break;
        }
        let mut entry = SP_DEVICE_INTERFACE_DATA {
            cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
            ..Default::default()
        };
        if unsafe { SetupDiEnumDeviceInterfaces(set.0, None, &guid, index, &mut entry) }.is_err() {
            break;
        }
        let Some(path) = interface_path(&set, &entry) else { continue };
        let Some((vid, pid)) = ids(&path) else { continue };
        let Some(metadata) = handle(&path, 0) else { continue };
        let mut preparsed = Default::default();
        if !unsafe { HidD_GetPreparsedData(metadata.0, &mut preparsed) }.as_bool() {
            continue;
        }
        let mut caps = HIDP_CAPS::default();
        let status = unsafe { HidP_GetCaps(preparsed, &mut caps) };
        unsafe { HidD_FreePreparsedData(preparsed) };
        if !status.is_ok() {
            continue;
        }
        let mut name = [0u16; 128];
        unsafe {
            HidD_GetProductString(metadata.0, name.as_mut_ptr().cast(), size_of_val(&name) as u32)
        };
        interfaces.push(Interface {
            path, vid, pid, page: caps.UsagePage, usage: caps.Usage, name: wide_string(&name), caps,
        });
    }
    interfaces
}

fn interface_path(set: &DeviceInfoSet, entry: &SP_DEVICE_INTERFACE_DATA) -> Option<String> {
    let mut size = 0;
    let _ = unsafe { SetupDiGetDeviceInterfaceDetailW(set.0, entry, None, 0, Some(&mut size), None) };
    if !(8..=65536).contains(&size) {
        return None;
    }
    let mut storage = vec![0u32; (size as usize).div_ceil(size_of::<u32>())];
    let detail = storage.as_mut_ptr().cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
    unsafe {
        (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
        SetupDiGetDeviceInterfaceDetailW(set.0, entry, Some(detail), size, None, None).ok()?;
        let path = std::ptr::addr_of!((*detail).DevicePath).cast::<u16>();
        let len = (size as usize - size_of::<u32>()) / size_of::<u16>();
        Some(wide_string(std::slice::from_raw_parts(path, len)).to_ascii_lowercase())
    }
}

fn wide_string(wide: &[u16]) -> String {
    String::from_utf16_lossy(wide.split(|ch| *ch == 0).next().unwrap_or_default())
}

pub(crate) struct Hid {
    handle: Handle,
    caps: HIDP_CAPS,
}

impl Hid {
    pub fn open(interface: &Interface, write: bool) -> Option<Self> {
        let access = if write { GENERIC_READ.0 | GENERIC_WRITE.0 } else { GENERIC_READ.0 };
        Some(Self { handle: handle(&interface.path, access)?, caps: interface.caps })
    }

    pub fn read(&self, timeout_ms: u32) -> Option<Vec<u8>> {
        let mut report = vec![0; self.caps.InputReportByteLength.into()];
        if report.is_empty() {
            return None;
        }
        let count = self.overlapped(timeout_ms, |state, count| unsafe {
            ReadFile(self.handle.0, Some(&mut report), Some(count), Some(state))
        })?;
        report.truncate(count);
        Some(report)
    }

    pub fn write(&self, bytes: &[u8]) -> Option<()> {
        let report = pad(bytes, self.caps.OutputReportByteLength)?;
        let count = self.overlapped(100, |state, count| unsafe {
            WriteFile(self.handle.0, Some(&report), Some(count), Some(state))
        })?;
        (count == report.len()).then_some(())
    }

    pub fn set_feature(&self, bytes: &[u8]) -> Option<()> {
        let report = pad(bytes, self.caps.FeatureReportByteLength)?;
        unsafe { HidD_SetFeature(self.handle.0, report.as_ptr().cast(), report.len() as u32) }
            .as_bool().then_some(())
    }

    pub fn feature(&self, id: u8) -> Option<Vec<u8>> {
        let mut report = pad(&[id], self.caps.FeatureReportByteLength)?;
        unsafe { HidD_GetFeature(self.handle.0, report.as_mut_ptr().cast(), report.len() as u32) }
            .as_bool().then_some(report)
    }

    fn overlapped(
        &self,
        timeout_ms: u32,
        io: impl FnOnce(*mut OVERLAPPED, *mut u32) -> windows::core::Result<()>,
    ) -> Option<usize> {
        let event = Handle(unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.ok()?);
        let mut state = OVERLAPPED { hEvent: event.0, ..Default::default() };
        let mut bytes = 0;
        if let Err(error) = io(&mut state, &mut bytes) {
            if error.code() != ERROR_IO_PENDING.to_hresult() {
                return None;
            }
            unsafe {
                if GetOverlappedResultEx(self.handle.0, &state, &mut bytes, timeout_ms, false).is_err() {
                    let _ = CancelIoEx(self.handle.0, Some(&state));
                    // The driver must release the request before its stack and buffer can be dropped.
                    let _ = GetOverlappedResult(self.handle.0, &state, &mut bytes, true);
                    return None;
                }
            }
        }
        Some(bytes as usize)
    }
}

fn pad(bytes: &[u8], capacity: u16) -> Option<Vec<u8>> {
    let capacity = usize::from(capacity);
    if bytes.is_empty() || bytes.len() > capacity {
        return None;
    }
    let mut report = vec![0; capacity];
    report[..bytes.len()].copy_from_slice(bytes);
    Some(report)
}
