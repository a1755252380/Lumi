use std::{sync::Arc, time::Instant};

use crate::config::AppConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioFlow {
    Render,
    Capture,
}

/// A tightly packed, premultiplied BGRA8 image.
#[derive(Debug, PartialEq, Eq)]
pub struct ArtworkBitmap {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MediaSessionInfo {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub lyric: Option<String>,
    pub is_playing: bool,
    pub is_video: bool,
    pub can_seek: bool,
    pub accent_rgb: Option<[u8; 3]>,
    pub artwork: Option<Arc<ArtworkBitmap>>,
    pub source_app: String,
    pub song_id: Option<u64>,
    pub volume: Option<(u32, bool)>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MediaProgress {
    pub position_seconds: f64,
    pub duration_seconds: f64,
    pub sampled_at: Instant,
}

impl MediaProgress {
    pub fn fraction(self, playing: bool) -> f32 {
        let elapsed = if playing {
            self.sampled_at.elapsed().as_secs_f64()
        } else {
            0.0
        };
        ((self.position_seconds + elapsed) / self.duration_seconds).clamp(0.0, 1.0) as f32
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum SystemIndicatorEvent {
    CapsLock(bool),
    ImeChinese(bool),
    Volume {
        level: f32,
        muted: bool,
    },
    Power {
        on_ac: bool,
        battery_percent: Option<u8>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceKind {
    Mouse,
    Keyboard,
    Headset,
    Controller,
    Earbuds,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceTransport {
    Bluetooth,
    BluetoothLe,
    UsbReceiver,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatteryReading {
    pub percent: u8,
    pub charging: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WirelessDevice {
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    pub transport: DeviceTransport,
    pub online: bool,
    pub battery: Option<BatteryReading>,
    pub left: Option<BatteryReading>,
    pub right: Option<BatteryReading>,
    pub case: Option<BatteryReading>,
}

impl WirelessDevice {
    pub fn lowest_battery(&self) -> Option<BatteryReading> {
        [self.battery, self.left, self.right, self.case]
            .into_iter()
            .flatten()
            .min_by_key(|reading| reading.percent)
    }

    pub fn charging_state(&self) -> Option<bool> {
        let mut known_not_charging = false;
        for reading in [self.battery, self.left, self.right, self.case].into_iter().flatten() {
            match reading.charging {
                Some(true) => return Some(true),
                Some(false) => known_not_charging = true,
                None => {}
            }
        }
        known_not_charging.then_some(false)
    }

    pub fn is_charging(&self) -> bool {
        self.charging_state() == Some(true)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceAlertKind {
    Connected,
    Disconnected,
    Offline,
    ChargingStarted { percent: Option<u8> },
    ChargingStopped { percent: Option<u8> },
    FullyCharged,
    LowBattery { percent: u8 },
}

#[derive(Clone, PartialEq, Eq)]
pub struct OtpAlert {
    pub source: String,
    pub code: String,
    pub subject: String,
    pub sender: String,
    pub expires_secs: u32,
    pub account_label: String,
    pub uid: Option<u32>,
}

impl std::fmt::Debug for OtpAlert {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OtpAlert").field("expires_secs", &self.expires_secs)
            .field("uid", &self.uid).finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailPreview {
    pub key: String,
    pub subject: String,
    pub sender: String,
    pub date: String,
    pub unread: bool,
    pub verification: bool,
}

#[derive(Debug, Default)]
pub struct MailboxPreview {
    pub accounts: Vec<String>,
    pub account_index: usize,
    pub entries: Vec<MailPreview>,
    pub unavailable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuotaStatus {
    Ok,
    Warning,
    Exhausted,
    Error(String),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QuotaBalanceDetails {
    pub granted: Option<f64>,
    pub topped_up: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct QuotaSnapshot {
    pub provider: String,
    pub source_account: String,
    pub account_label: String,
    pub used: f64,
    pub limit: f64,
    pub unit: String,
    pub reset_at: Option<String>,
    pub window_seconds: Option<i64>,
    pub balance_details: Option<QuotaBalanceDetails>,
    pub status: QuotaStatus,
    pub accent_rgb: Option<[u8; 3]>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PluginDockWidget {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub progress: Option<f32>,
    pub accent_rgb: Option<[u8; 3]>,
    pub target_bar: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PluginIslandCard {
    pub id: String,
    pub title: String,
    pub body: String,
    pub progress: Option<f32>,
    pub badge: Option<String>,
    pub accent_rgb: Option<[u8; 3]>,
}

/// Bounded view of the existing workspace panel for the island.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct WorkspacePreview {
    pub revision: u64,
    pub files: Vec<String>,
    pub clipboard_enabled: bool,
    pub clipboard_has_unpinned: bool,
    pub clipboard: Vec<ClipboardPreview>,
}

impl std::fmt::Debug for WorkspacePreview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkspacePreview")
            .field("files", &self.files.len())
            .field("clipboard", &self.clipboard.len())
            .finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct ClipboardPreview {
    pub text: String,
    pub pinned: bool,
    pub copied_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspaceOperation {
    OpenFile(usize),
    RemoveFile(usize),
    CopyText(usize),
    PinText(usize),
    RemoveText(usize),
    ClearShelf,
    ClearClipboard,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceAction {
    pub revision: u64,
    pub operation: WorkspaceOperation,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PluginToast {
    pub title: String,
    pub detail: String,
    pub duration_ms: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PluginUiPayload {
    Registrations {
        widgets: Vec<PluginDockWidget>,
        cards: Vec<PluginIslandCard>,
    },
    Toast(PluginToast),
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WeatherForecastSlot {
    pub hour: String,
    pub temp_c: f32,
    pub code: u16,
    pub precip_prob: u8,
    pub is_night: bool,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WeatherDailySlot {
    pub day: String,
    pub code: u16,
    pub precip_prob: u8,
    pub min_c: f32,
    pub max_c: f32,
    pub sunrise: String,
    pub sunset: String,
    pub uv_max: f32,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WeatherSnapshot {
    pub city: String,
    pub latitude: f64,
    pub longitude: f64,
    pub temp_c: f32,
    pub feels_like_c: f32,
    pub condition: String,
    pub humidity: u8,
    pub wind_speed_kmh: f32,
    pub wind_direction_deg: f32,
    pub uv_index: f32,
    pub aqi: Option<u16>,
    pub pm2_5: Option<f32>,
    pub sunrise: String,
    pub sunset: String,
    pub updated_at: String,
    pub code: u16,
    pub is_night: bool,
    pub slots: Vec<WeatherForecastSlot>,
    pub daily: Vec<WeatherDailySlot>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentFileEntry {
    pub name: String,
    pub ext: String,
    pub path: String,
    pub modified_unix: u64,
}

/// 桌面组件或宿主发出的统一媒体播放控制命令。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MediaControlCommand {
    TogglePlayPause,
    Previous,
    Next,
    Seek(f64),
}

#[derive(Debug)]
pub enum LumiEvent {
    ConfigChanged,
    AssistantUpdate,
    AssistantTimer(Option<String>),
    ConfigReloaded(Box<AppConfig>),
    FullscreenStateChanged(bool),
    AudioEndpointsChanged,
    AudioDefaultChanged {
        flow: AudioFlow,
        device_id: String,
        display_name: String,
    },
    SpectrumReady([f32; 64]),
    SpectrumIdle,
    DeviceUpdated(Vec<WirelessDevice>),
    DeviceAlert { name: String, kind: DeviceAlertKind },
    OtpDetected(OtpAlert),
    MailboxUpdated(MailboxPreview),
    MailPreviewLoaded { key: String, body: Option<String> },
    QuotaUpdated(Vec<QuotaSnapshot>),
    WeatherUpdated(WeatherSnapshot),
    RecentFilesUpdated(Vec<RecentFileEntry>),
    WorkspaceUpdated(WorkspacePreview),
    IslandFileDragHover(bool),
    IslandFilesDropped(Vec<std::path::PathBuf>),
    IslandShelfFilled(WorkspacePreview),
    PluginPayload(PluginUiPayload),
    MediaUpdated(Option<MediaSessionInfo>),
    MediaProgressUpdated(Option<MediaProgress>),
    LyricsUpdated(Option<Arc<crate::lyrics::SharedLyrics>>),
    MediaControl(MediaControlCommand),
    SystemIndicator(SystemIndicatorEvent),
    WallpaperThemeChanged(Option<bool>),
    WallpaperApplied { id: Option<String>, title: String, light: Option<bool> },
    DesktopWidgetsUpdated(Box<crate::config::DesktopWidgets>),
    DesktopLyricsUpdated(Box<crate::config::DesktopLyrics>),
    CompanionStatus { persona: String, message: String, status: String },
    OpenCompanionChat,
    OpenSettings,
    Quit,
}
