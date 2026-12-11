#![allow(non_snake_case)]

use windows::Win32::{
    Foundation::BOOL,
    Media::Audio::{ERole, WAVEFORMATEX, eCommunications, eConsole, eMultimedia},
    System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    UI::Shell::PropertiesSystem::PROPERTYKEY,
};
use windows_core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, PCWSTR, PROPVARIANT, Result};

use crate::{ComApartment, endpoint_id};

const CLSID_POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

#[repr(C)]
struct DeviceShareMode {
    mode: i32,
    flags: i32,
}

// Windows 7+ interface. The ten methods before SetDefaultEndpoint are ABI slots.
#[windows_core::interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn GetMixFormat(&self, id: PCWSTR, format: *mut *mut WAVEFORMATEX) -> HRESULT;
    fn GetDeviceFormat(&self, id: PCWSTR, default: BOOL, format: *mut *mut WAVEFORMATEX)
    -> HRESULT;
    fn ResetDeviceFormat(&self, id: PCWSTR) -> HRESULT;
    fn SetDeviceFormat(
        &self,
        id: PCWSTR,
        endpoint: *mut WAVEFORMATEX,
        mix: *mut WAVEFORMATEX,
    ) -> HRESULT;
    fn GetProcessingPeriod(
        &self,
        id: PCWSTR,
        default: BOOL,
        period: *mut i64,
        minimum: *mut i64,
    ) -> HRESULT;
    fn SetProcessingPeriod(&self, id: PCWSTR, period: *mut i64) -> HRESULT;
    fn GetShareMode(&self, id: PCWSTR, mode: *mut DeviceShareMode) -> HRESULT;
    fn SetShareMode(&self, id: PCWSTR, mode: *mut DeviceShareMode) -> HRESULT;
    fn GetPropertyValue(
        &self,
        id: PCWSTR,
        fx_store: BOOL,
        key: *const PROPERTYKEY,
        value: *mut PROPVARIANT,
    ) -> HRESULT;
    fn SetPropertyValue(
        &self,
        id: PCWSTR,
        fx_store: BOOL,
        key: *const PROPERTYKEY,
        value: *mut PROPVARIANT,
    ) -> HRESULT;
    fn SetDefaultEndpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
    fn SetEndpointVisibility(&self, id: PCWSTR, visible: BOOL) -> HRESULT;
}

const _: () = {
    let slot = std::mem::size_of::<usize>();
    assert!(std::mem::offset_of!(IPolicyConfig_Vtbl, SetDefaultEndpoint) == 13 * slot);
    assert!(std::mem::offset_of!(IPolicyConfig_Vtbl, SetEndpointVisibility) == 14 * slot);
};

/// Sets the default endpoint for the console, multimedia, and communications roles.
///
/// Windows applies each role independently. An error can leave earlier roles updated.
pub fn set_default_endpoint(device_id: &str) -> Result<()> {
    let id = endpoint_id(device_id)?;
    let _com = ComApartment::initialize()?;
    let policy: IPolicyConfig =
        unsafe { CoCreateInstance(&CLSID_POLICY_CONFIG_CLIENT, None, CLSCTX_INPROC_SERVER)? };

    for role in [eConsole, eMultimedia, eCommunications] {
        unsafe { policy.SetDefaultEndpoint(PCWSTR(id.as_ptr()), role).ok()? };
    }
    Ok(())
}
