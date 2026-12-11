use std::sync::Arc;

use lumi_audio::{AudioFlow, AudioNotifier, list_endpoints};
use lumi_core::config::Audio;
use windows::Win32::System::Com::{
    APTTYPE, APTTYPE_MAINSTA, APTTYPE_STA, APTTYPEQUALIFIER, COINIT_APARTMENTTHREADED,
    CoGetApartmentType, CoInitializeEx, CoUninitialize,
};
use windows_core::Result;

struct Sta;

impl Sta {
    fn initialize() -> Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
        Ok(Self)
    }
}

impl Drop for Sta {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

#[test]
fn enumerates_live_endpoints_and_releases_notifier_on_sta() -> Result<()> {
    let _sta = Sta::initialize()?;
    let config = Audio {
        hidden_devices: Vec::new(),
        ..Audio::default()
    };

    for flow in [AudioFlow::Render, AudioFlow::Capture] {
        let endpoints = list_endpoints(flow, &config)?;
        eprintln!("{flow:?}: {} active endpoints", endpoints.len());
        for endpoint in &endpoints {
            assert_eq!(endpoint.flow, flow);
            assert!(!endpoint.id.is_empty());
            assert!(!endpoint.raw_name.is_empty());
            assert!((0.0..=1.0).contains(&endpoint.volume));
        }
    }

    let lifetime = Arc::new(());
    let marker = Arc::clone(&lifetime);
    let notifier = AudioNotifier::new(
        &config,
        Box::new(move |_| {
            let _ = &marker;
        }),
    )?;
    assert_eq!(Arc::strong_count(&lifetime), 2);
    drop(notifier);
    assert_eq!(Arc::strong_count(&lifetime), 1);

    let mut apartment = APTTYPE::default();
    let mut qualifier = APTTYPEQUALIFIER::default();
    unsafe { CoGetApartmentType(&mut apartment, &mut qualifier)? };
    assert!(apartment == APTTYPE_STA || apartment == APTTYPE_MAINSTA);
    Ok(())
}
