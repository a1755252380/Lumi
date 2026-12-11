use super::*;

fn endpoint(id: &str, name: &str, is_default: bool) -> AudioEndpoint {
    AudioEndpoint {
        id: id.into(),
        raw_name: name.into(),
        display_name: name.into(),
        icon: None,
        flow: AudioFlow::Render,
        is_default,
        volume: 0.5,
        muted: false,
    }
}

#[test]
fn aliases_match_id_or_name_and_prefer_id() {
    let mut config = Audio::default();
    config.aliases.insert(
        "HÉADPHONES".into(),
        AudioAlias {
            label: "Headset".into(),
            icon: "headset".into(),
        },
    );
    config.aliases.insert(
        "USB".into(),
        AudioAlias {
            label: "USB headset".into(),
            icon: "usb".into(),
        },
    );
    let mut devices = vec![
        endpoint("usb", "Héadphones", true),
        endpoint("jack", "Héadphones", false),
    ];

    apply_config(&mut devices, &config);

    assert_eq!(devices[0].display_name, "USB headset");
    assert_eq!(devices[0].icon.as_deref(), Some("usb"));
    assert_eq!(devices[1].display_name, "Headset");
    assert_eq!(devices[1].icon.as_deref(), Some("headset"));
    assert_eq!(devices[1].raw_name, "Héadphones");
}

#[test]
fn hidden_devices_are_filtered_by_id_and_name_except_when_alone() {
    let config = Audio {
        hidden_devices: vec!["HDMI-ID".into(), "DIGITAL OUTPUT".into()],
        ..Audio::default()
    };
    let hdmi = endpoint("hdmi-id", "HDMI", true);
    let digital = endpoint("spdif", "Digital Output", false);
    let speakers = endpoint("analog", "Speakers", false);
    let mut devices = vec![hdmi.clone(), digital.clone(), speakers.clone()];
    apply_config(&mut devices, &config);
    assert_eq!(devices, vec![speakers]);

    let mut devices = vec![hdmi.clone(), digital];
    apply_config(&mut devices, &config);
    assert!(devices.is_empty());

    let mut devices = vec![hdmi.clone()];
    apply_config(&mut devices, &config);
    assert_eq!(devices, vec![hdmi]);
}

#[test]
fn cycle_advances_wraps_and_skips_hidden_devices() {
    let config = Audio {
        hidden_devices: vec!["hidden".into()],
        ..Audio::default()
    };
    let mut devices = [
        endpoint("a", "Speakers", true),
        endpoint("hidden", "HDMI", false),
        endpoint("c", "Headset", false),
    ];
    assert_eq!(next_endpoint(&devices, &config), Some(2));

    devices[0].is_default = false;
    devices[2].is_default = true;
    assert_eq!(next_endpoint(&devices, &config), Some(0));

    devices[2].is_default = false;
    assert_eq!(next_endpoint(&devices, &config), Some(0));
    assert_eq!(next_endpoint(&devices[1..2], &config), None);
    assert_eq!(next_endpoint(&[], &config), None);

    devices[0].is_default = true;
    assert_eq!(next_endpoint(&devices[..2], &config), None);
}

#[test]
fn reapply_current_render_default_within_250_ms() -> Result<()> {
    use std::time::{Duration, Instant};

    use windows::Win32::Media::Audio::{eCommunications, eMultimedia};

    let _com = ComApartment::initialize()?;
    let enumerator = enumerator()?;
    let flow = AudioFlow::Render;
    let roles = [eConsole, eMultimedia, eCommunications];
    let Some(id) = default_id(&enumerator, flow, eConsole)? else {
        eprintln!("Skipping live switch: this session has no default render endpoint");
        return Ok(());
    };
    for role in roles {
        if default_id(&enumerator, flow, role)?.as_ref() != Some(&id) {
            eprintln!("Skipping live switch: render defaults differ by role");
            return Ok(());
        }
    }

    let start = Instant::now();
    policy_config::set_default_endpoint(&id)?;
    let elapsed = start.elapsed();
    eprintln!("Reapplied the same render endpoint for all roles in {elapsed:?}");
    assert!(
        elapsed < Duration::from_millis(250),
        "switch took {elapsed:?}"
    );

    for role in roles {
        assert_eq!(default_id(&enumerator, flow, role)?.as_ref(), Some(&id));
    }
    Ok(())
}
