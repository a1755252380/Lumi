mod endpoints;
pub mod loopback;
mod process;
pub mod preview;
mod policy_config;
mod sessions;
pub mod spectrum;

pub use lumi_core::event::AudioFlow;
pub use endpoints::{
    AudioEndpoint, AudioNotifier, cycle_default, list_endpoints, set_mute, set_volume,
};
pub use policy_config::set_default_endpoint;
pub use sessions::{AudioSession, list_audio_sessions, set_session_mute, set_session_volume};

use std::{marker::PhantomData, rc::Rc};

use windows::Win32::{
    Foundation::{E_INVALIDARG, RPC_E_CHANGED_MODE},
    System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize},
};
use windows_core::{Error, HSTRING, Result};

struct ComApartment {
    uninitialize: bool,
    thread: PhantomData<Rc<()>>,
}

impl ComApartment {
    fn initialize() -> Result<Self> {
        let status = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let uninitialize = status != RPC_E_CHANGED_MODE;
        if uninitialize {
            status.ok()?;
        }
        Ok(Self {
            uninitialize,
            thread: PhantomData,
        })
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.uninitialize {
            unsafe { CoUninitialize() };
        }
    }
}

fn endpoint_id(device_id: &str) -> Result<HSTRING> {
    if device_id.is_empty() || device_id.contains('\0') {
        return Err(Error::new(E_INVALIDARG, "Invalid audio endpoint ID"));
    }
    Ok(HSTRING::from(device_id))
}
