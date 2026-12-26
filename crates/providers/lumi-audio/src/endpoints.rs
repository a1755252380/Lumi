use std::{
    ffi::c_void,
    panic::{AssertUnwindSafe, catch_unwind},
    ptr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use lumi_core::{
    config::{Audio, AudioAlias},
    event::{AudioFlow, LumiEvent},
};
use windows::Win32::{
    Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
    Foundation::{E_INVALIDARG, ERROR_NOT_FOUND},
    Media::Audio::{
        DEVICE_STATE, DEVICE_STATE_ACTIVE, EDataFlow, ERole, Endpoints::IAudioEndpointVolume,
        IMMDevice, IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl,
        MMDeviceEnumerator, eCapture, eConsole, eRender,
    },
    System::{
        Com::{
            CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, STGM_READ,
            StructuredStorage::PropVariantToStringAlloc,
        },
        Threading::{
            CloseThreadpoolWork, CreateThreadpoolWork, PTP_CALLBACK_INSTANCE, PTP_WORK,
            SubmitThreadpoolWork, WaitForThreadpoolWorkCallbacks,
        },
    },
    UI::Shell::PropertiesSystem::PROPERTYKEY,
};
use windows_core::{Error, PCWSTR, PWSTR, Result};

use crate::{ComApartment, endpoint_id, policy_config};

#[derive(Debug, Clone, PartialEq)]
pub struct AudioEndpoint {
    pub id: String,
    pub raw_name: String,
    pub display_name: String,
    pub icon: Option<String>,
    pub flow: AudioFlow,
    pub is_default: bool,
    pub volume: f32,
    pub muted: bool,
}

fn enumerator() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER) }
}

fn data_flow(flow: AudioFlow) -> EDataFlow {
    match flow {
        AudioFlow::Render => eRender,
        AudioFlow::Capture => eCapture,
    }
}

// Both IMMDevice::GetId and PropVariantToStringAlloc return COM task allocator strings.
fn take_string(value: PWSTR) -> Result<String> {
    let result = unsafe { value.to_string() };
    unsafe { CoTaskMemFree(Some(value.0.cast())) };
    Ok(result?)
}

fn friendly_name(device: &IMMDevice) -> Result<String> {
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ)?;
        let value = store.GetValue(&PKEY_Device_FriendlyName)?;
        take_string(PropVariantToStringAlloc(&value)?)
    }
}

pub(crate) fn device_id(device: &IMMDevice) -> Result<String> {
    take_string(unsafe { device.GetId()? })
}

pub(crate) fn default_id(
    enumerator: &IMMDeviceEnumerator,
    flow: AudioFlow,
    role: ERole,
) -> Result<Option<String>> {
    match unsafe { enumerator.GetDefaultAudioEndpoint(data_flow(flow), role) } {
        Ok(device) => Ok(Some(device_id(&device)?)),
        Err(error) if error.code() == ERROR_NOT_FOUND.to_hresult() => Ok(None),
        Err(error) => Err(error),
    }
}

fn matches_key(key: &str, value: &str) -> bool {
    key.eq_ignore_ascii_case(value)
        || ((!key.is_ascii() || !value.is_ascii()) && key.to_lowercase() == value.to_lowercase())
}

fn alias<'a>(config: &'a Audio, id: &str, raw_name: &str) -> Option<&'a AudioAlias> {
    // An alias for a specific device wins when several devices share a friendly name.
    [id, raw_name].into_iter().find_map(|value| {
        config.aliases.get(value).or_else(|| {
            config
                .aliases
                .iter()
                .find_map(|(key, alias)| matches_key(key, value).then_some(alias))
        })
    })
}

fn is_hidden(config: &Audio, endpoint: &AudioEndpoint) -> bool {
    config
        .hidden_devices
        .iter()
        .any(|key| matches_key(key, &endpoint.id) || matches_key(key, &endpoint.raw_name))
}

fn apply_config(endpoints: &mut Vec<AudioEndpoint>, config: &Audio) {
    if endpoints.len() > 1 {
        endpoints.retain(|endpoint| !is_hidden(config, endpoint));
    }
    for endpoint in endpoints {
        if let Some(alias) = alias(config, &endpoint.id, &endpoint.raw_name) {
            endpoint.display_name.clone_from(&alias.label);
            endpoint.icon = Some(alias.icon.clone());
        }
    }
}

/// Lists active endpoints in stable ID order, retaining a hidden endpoint if it is the sole device.
pub fn list_endpoints(flow: AudioFlow, config: &Audio) -> Result<Vec<AudioEndpoint>> {
    let _com = ComApartment::initialize()?;
    let enumerator = enumerator()?;
    let collection =
        unsafe { enumerator.EnumAudioEndpoints(data_flow(flow), DEVICE_STATE_ACTIVE)? };
    let current = default_id(&enumerator, flow, eConsole)?;
    let count = unsafe { collection.GetCount()? };
    let mut endpoints = Vec::with_capacity(count as usize);
    for index in 0..count {
        let device = unsafe { collection.Item(index)? };
        let id = device_id(&device)?;
        let raw_name = friendly_name(&device)?;
        let volume: IAudioEndpointVolume = unsafe { device.Activate(CLSCTX_INPROC_SERVER, None)? };
        endpoints.push(AudioEndpoint {
            is_default: current.as_ref() == Some(&id),
            id,
            display_name: raw_name.clone(),
            raw_name,
            icon: None,
            flow,
            volume: unsafe { volume.GetMasterVolumeLevelScalar()? },
            muted: unsafe { volume.GetMute()?.as_bool() },
        });
    }
    apply_config(&mut endpoints, config);
    endpoints.sort_unstable_by(|a, b| a.id.cmp(&b.id));
    Ok(endpoints)
}

fn with_endpoint_volume(
    device_id: &str,
    action: impl FnOnce(IAudioEndpointVolume) -> Result<()>,
) -> Result<()> {
    let id = endpoint_id(device_id)?;
    let _com = ComApartment::initialize()?;
    let enumerator = enumerator()?;
    let device = unsafe { enumerator.GetDevice(PCWSTR(id.as_ptr()))? };
    action(unsafe { device.Activate(CLSCTX_INPROC_SERVER, None)? })
}

/// Sets endpoint volume, clamping the scalar to the range 0.0 through 1.0.
pub fn set_volume(device_id: &str, volume: f32) -> Result<()> {
    if volume.is_nan() {
        return Err(Error::new(E_INVALIDARG, "Audio volume cannot be NaN"));
    }
    with_endpoint_volume(device_id, |endpoint| unsafe {
        endpoint.SetMasterVolumeLevelScalar(volume.clamp(0.0, 1.0), ptr::null())
    })
}

pub fn set_mute(device_id: &str, muted: bool) -> Result<()> {
    with_endpoint_volume(device_id, |endpoint| unsafe {
        endpoint.SetMute(muted, ptr::null())
    })
}

fn next_endpoint(endpoints: &[AudioEndpoint], config: &Audio) -> Option<usize> {
    let current = endpoints.iter().position(|endpoint| endpoint.is_default);
    let start = current.map_or(0, |index| index + 1);
    (start..endpoints.len())
        .chain(0..start)
        .find(|&index| Some(index) != current && !is_hidden(config, &endpoints[index]))
}

/// Selects the next non-hidden endpoint, or returns `None` when there is no candidate.
pub fn cycle_default(flow: AudioFlow, config: &Audio) -> Result<Option<AudioEndpoint>> {
    let mut endpoints = list_endpoints(flow, config)?;
    let Some(index) = next_endpoint(&endpoints, config) else {
        return Ok(None);
    };
    let mut endpoint = endpoints.swap_remove(index);
    policy_config::set_default_endpoint(&endpoint.id)?;
    endpoint.is_default = true;
    Ok(Some(endpoint))
}

enum Notification {
    Endpoints,
    Default { flow: AudioFlow, id: String },
}

impl Notification {
    fn into_event(self, config: &Audio) -> LumiEvent {
        match self {
            Self::Endpoints => LumiEvent::AudioEndpointsChanged,
            Self::Default { flow, id } => {
                let display_name = if id.is_empty() {
                    String::new()
                } else {
                    let raw_name = notification_name(&id).unwrap_or_else(|_| id.clone());
                    alias(config, &id, &raw_name).map_or(raw_name, |alias| alias.label.clone())
                };
                LumiEvent::AudioDefaultChanged {
                    flow,
                    device_id: id,
                    display_name,
                }
            }
        }
    }
}

fn notification_name(id: &str) -> Result<String> {
    let _com = ComApartment::initialize()?;
    let id = endpoint_id(id)?;
    let enumerator = enumerator()?;
    let device = unsafe { enumerator.GetDevice(PCWSTR(id.as_ptr()))? };
    friendly_name(&device)
}

#[derive(Default)]
struct Pending {
    events: Vec<Notification>,
    scheduled: bool,
}

impl Pending {
    // 端点列表、播放默认值和录音默认值各占一个槽位，回调风暴只提交一次工作。
    fn push(&mut self, event: Notification) -> bool {
        self.events.retain(|old| match (old, &event) {
            (Notification::Endpoints, Notification::Endpoints) => false,
            (Notification::Default { flow: a, .. }, Notification::Default { flow: b, .. }) => {
                a != b
            }
            _ => true,
        });
        self.events.push(event);
        !std::mem::replace(&mut self.scheduled, true)
    }
}

struct NotificationDispatch {
    pending: Mutex<Pending>,
    active: AtomicBool,
    callback: Box<dyn Fn(LumiEvent) + Send + Sync>,
    config: Audio,
}

unsafe extern "system" fn dispatch(_: PTP_CALLBACK_INSTANCE, context: *mut c_void, _: PTP_WORK) {
    // NotificationWork 等待回调退出后才释放上下文，查询设备期间不占用队列锁。
    let state = unsafe { &*context.cast::<NotificationDispatch>() };
    while state.active.load(Ordering::Acquire) {
        let event = {
            let Ok(mut pending) = state.pending.lock() else {
                return;
            };
            if pending.events.is_empty() {
                pending.scheduled = false;
                return;
            }
            pending.events.remove(0)
        };
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let event = event.into_event(&state.config);
            if state.active.load(Ordering::Acquire) {
                (state.callback)(event);
            }
        }));
    }
}

struct NotificationWork {
    handle: PTP_WORK,
    _state: Arc<NotificationDispatch>,
}

impl Drop for NotificationWork {
    fn drop(&mut self) {
        unsafe {
            WaitForThreadpoolWorkCallbacks(self.handle, true);
            CloseThreadpoolWork(self.handle);
        }
    }
}

#[windows_core::implement(IMMNotificationClient)]
struct NotificationClient {
    work: NotificationWork,
}

impl NotificationClient {
    fn enqueue(&self, notification: Notification) {
        // The COM callback only queues work. Device queries and caller code run on the pool.
        let state = &self.work._state;
        if state.active.load(Ordering::Acquire)
            && state
                .pending
                .lock()
                .is_ok_and(|mut pending| pending.push(notification))
        {
            unsafe { SubmitThreadpoolWork(self.work.handle) };
        }
    }
}

#[allow(non_snake_case)]
impl IMMNotificationClient_Impl for NotificationClient_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        self.enqueue(Notification::Endpoints);
        Ok(())
    }

    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        self.enqueue(Notification::Endpoints);
        Ok(())
    }

    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        self.enqueue(Notification::Endpoints);
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        self.enqueue(Notification::Endpoints);
        Ok(())
    }

    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, id: &PCWSTR) -> Result<()> {
        if role != eConsole {
            return Ok(());
        }
        let flow = if flow == eRender {
            AudioFlow::Render
        } else if flow == eCapture {
            AudioFlow::Capture
        } else {
            return Ok(());
        };
        // Copy the ID before returning, since Windows owns the callback argument.
        let id = if id.is_null() {
            String::new()
        } else {
            String::from_utf16_lossy(unsafe { id.as_wide() })
        };
        self.enqueue(Notification::Default { flow, id });
        Ok(())
    }
}

/// Registers CoreAudio notifications for the lifetime of this value.
///
/// Create and drop it on the same thread. The callback runs on the Windows
/// thread pool and should forward events promptly. Drop waits for callbacks
/// already running. Default events use the aliases supplied at registration.
/// An empty device ID and display name indicate that Windows cleared the default.
pub struct AudioNotifier {
    enumerator: IMMDeviceEnumerator,
    client: IMMNotificationClient,
    _com: Option<ComApartment>,
    dispatch: Arc<NotificationDispatch>,
}

impl AudioNotifier {
    pub fn new(config: &Audio, callback: Box<dyn Fn(LumiEvent) + Send + Sync>) -> Result<Self> {
        let com = ComApartment::initialize()?;
        retry_unregister()?;
        let enumerator = enumerator()?;
        let state = Arc::new(NotificationDispatch {
            pending: Mutex::default(),
            active: AtomicBool::new(true),
            callback,
            config: config.clone(),
        });
        let handle = unsafe {
            CreateThreadpoolWork(
                Some(dispatch),
                Some(Arc::as_ptr(&state).cast_mut().cast()),
                None,
            )?
        };
        let client: IMMNotificationClient = NotificationClient {
            work: NotificationWork {
                handle,
                _state: state.clone(),
            },
        }
        .into();
        unsafe { enumerator.RegisterEndpointNotificationCallback(&client)? };
        Ok(Self {
            enumerator,
            client,
            _com: Some(com),
            dispatch: state,
        })
    }
}

// CoreAudio 借用回调指针。每个 COM 线程最多保留一个注销失败的注册，
// 下次注册前先重试。线程退出仍失败时，必须保证系统借用的回调继续存活。
struct DeferredRegistration {
    enumerator: IMMDeviceEnumerator,
    client: Option<IMMNotificationClient>,
    _com: Option<ComApartment>,
}

impl Drop for DeferredRegistration {
    fn drop(&mut self) {
        if let Some(client) = self.client.take()
            && unregister(&self.enumerator, &client).is_err()
        {
            std::mem::forget(client);
        }
    }
}

thread_local! {
    static DEFERRED: std::cell::RefCell<Option<DeferredRegistration>> = const { std::cell::RefCell::new(None) };
}

fn unregister(enumerator: &IMMDeviceEnumerator, client: &IMMNotificationClient) -> Result<()> {
    match unsafe { enumerator.UnregisterEndpointNotificationCallback(client) } {
        Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => Ok(()),
        result => result,
    }
}

fn retry_unregister() -> Result<()> {
    DEFERRED.with(|slot| {
        let mut slot = slot.borrow_mut();
        if let Some(old) = slot.as_mut()
            && let Some(client) = old.client.as_ref()
        {
            unregister(&old.enumerator, client)?;
            old.client.take();
            *slot = None;
        }
        Ok(())
    })
}

impl Drop for AudioNotifier {
    fn drop(&mut self) {
        self.dispatch.active.store(false, Ordering::Release);
        if let Err(error) = unregister(&self.enumerator, &self.client) {
            eprintln!("Unable to unregister CoreAudio notifications: {error}");
            let deferred = DeferredRegistration {
                enumerator: self.enumerator.clone(),
                client: Some(self.client.clone()),
                _com: self._com.take(),
            };
            let _ = DEFERRED.try_with(|slot| slot.replace(Some(deferred)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn endpoint_burst_uses_three_slots_and_one_wake() {
        let mut pending = Pending::default();
        assert!(pending.push(Notification::Endpoints));
        for n in 0..10000 {
            for flow in [AudioFlow::Render, AudioFlow::Capture] {
                assert!(!pending.push(Notification::Default {
                    flow,
                    id: n.to_string()
                }));
            }
            assert!(!pending.push(Notification::Endpoints));
        }
        assert_eq!(pending.events.len(), 3);
        assert!(matches!(&pending.events[0],Notification::Default{id,..} if id=="9999"));
    }
}
