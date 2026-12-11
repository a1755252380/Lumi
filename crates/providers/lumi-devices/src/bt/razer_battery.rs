use hidapi::{HidApi, HidDevice};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

const RAZER_VID: u16 = 0x1532;
// 8K 及新款接收器通常为 0x1F，保留 0x3F / 0xFF 兜底
const TX_IDS: [u8; 3] = [0x1F, 0x3F, 0xFF];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatteryState {
    pub level: u8,         // 0..=100
    pub is_charging: bool,
    pub is_sleeping: bool, // 接收器在线，但鼠标休眠或已关机
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceSnapshot {
    pub id: String,
    pub name: String,
    pub state: BatteryState,
}

struct OpenedRazer {
    dev: HidDevice,
    tx_id: u8,
    id: String,
    name: String,
}

enum QueryResult {
    Ok(u8, u8),
    Offline, // 接收器在线但鼠标未响应（休眠/关机/超时）
    IoError, // HID 句柄失效或接收器拔出
}

pub struct BatteryMonitor {
    running: Arc<AtomicBool>,
    refresh: Arc<AtomicBool>,
}

impl BatteryMonitor {
    /// 启动后台监听线程，仅在电量、充电、休眠或连接状态变化时触发回调
    pub fn start<F>(interval: Duration, mut on_change: F) -> Self
    where
        F: FnMut(Option<DeviceSnapshot>) + Send + 'static,
    {
        let running = Arc::new(AtomicBool::new(true));
        let refresh = Arc::new(AtomicBool::new(false));
        let flag = running.clone();
        let refresh_flag = refresh.clone();

        let _ = thread::Builder::new().name("aether-razer-battery".into()).spawn(move || {
            let Ok(mut api) = HidApi::new() else {
                return;
            };

            let mut cached: Option<OpenedRazer> = None;
            let mut last_state: Option<DeviceSnapshot> = None;
            let mut is_sleeping = false;
            let mut woke_by_mouse = false;
            let mut wake_cooldown_until: Option<Instant> = None;
            let mut detector = MouseWakeDetector::new();

            while flag.load(Ordering::Relaxed) {
                let forced = refresh_flag.swap(false, Ordering::Relaxed);
                if cached.is_none() {
                    cached = find_razer_device(&mut api);
                }

                if let Some(ref opened) = cached {
                    let from_wake = std::mem::take(&mut woke_by_mouse);
                    let reading = if from_wake && !forced {
                        read_battery_on_wake(&opened.dev, opened.tx_id, &flag)
                    } else {
                        read_battery(&opened.dev, opened.tx_id)
                    };

                    match reading {
                        BatteryReading::Active { level, is_charging } => {
                            is_sleeping = false;
                            wake_cooldown_until = None;
                            let next = DeviceSnapshot {
                                id: opened.id.clone(),
                                name: opened.name.clone(),
                                state: BatteryState {
                                    level,
                                    is_charging,
                                    is_sleeping: false,
                                },
                            };
                            if forced || last_state.as_ref() != Some(&next) {
                                last_state = Some(next.clone());
                                on_change(Some(next));
                            }
                        }
                        BatteryReading::Sleeping => {
                            is_sleeping = true;
                            // 若唤醒触发后仍处于休眠/离线（例如用的是触控板或副鼠标），冷却 10 秒防刷包
                            if from_wake {
                                wake_cooldown_until = Some(Instant::now() + Duration::from_secs(10));
                            }
                            if let Some(prev) = last_state.as_ref() {
                                let next = DeviceSnapshot {
                                    state: BatteryState {
                                        is_sleeping: true,
                                        ..prev.state
                                    },
                                    ..prev.clone()
                                };
                                if last_state.as_ref() != Some(&next) {
                                    last_state = Some(next.clone());
                                    on_change(Some(next));
                                }
                            }
                        }
                        BatteryReading::Disconnected => {
                            cached = None;
                            is_sleeping = false;
                            wake_cooldown_until = None;
                            if last_state.take().is_some() {
                                on_change(None);
                            }
                        }
                    }
                }

                let wait_total = if cached.is_some() {
                    interval
                } else {
                    Duration::from_secs(5)
                };

                if is_sleeping {
                    detector.reset();
                }

                let step = Duration::from_millis(250);
                let mut waited = Duration::ZERO;
                while waited < wait_total && flag.load(Ordering::Relaxed) {
                    if refresh_flag.load(Ordering::Relaxed) {
                        break;
                    }
                    thread::sleep(step);
                    waited += step;

                    // 仅在休眠态检测鼠标活动，活跃期零轮询开销
                    if is_sleeping {
                        let active = detector.has_activity();
                        let in_cooldown = wake_cooldown_until
                            .map(|t| Instant::now() < t)
                            .unwrap_or(false);

                        if active && !in_cooldown {
                            woke_by_mouse = true;
                            break;
                        }
                    }
                }
            }
        });

        Self { running, refresh }
    }

    pub fn refresh(&self) {
        self.refresh.store(true, Ordering::Relaxed);
    }

    pub fn stop(&self) {
        self.running.store(false, Ordering::Relaxed);
    }
}

impl Drop for BatteryMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

enum BatteryReading {
    Active { level: u8, is_charging: bool },
    Sleeping,
    Disconnected,
}

/// 构造 91 字节雷蛇 HID Feature Report（buf[0] 为 Report ID 0x00）
fn build_report(tx_id: u8, cmd_class: u8, cmd_id: u8) -> [u8; 91] {
    let mut buf = [0u8; 91];
    let r = &mut buf[1..91];
    r[0] = 0x00; // Status: 新指令
    r[1] = tx_id;
    r[5] = 0x02; // Data size
    r[6] = cmd_class;
    r[7] = cmd_id;

    let mut crc = 0u8;
    for &b in &r[2..88] {
        crc ^= b;
    }
    r[88] = crc;
    buf
}

fn query_command(dev: &HidDevice, tx_id: u8, cmd_class: u8, cmd_id: u8) -> QueryResult {
    let req = build_report(tx_id, cmd_class, cmd_id);
    if dev.send_feature_report(&req).is_err() {
        return QueryResult::IoError;
    }

    // 8K 接收器在 Windows 下响应较慢，等待 180ms 避免 0x04 超时
    thread::sleep(Duration::from_millis(180));

    for _ in 0..2 {
        let mut resp = [0u8; 91];
        resp[0] = 0x00;
        let Ok(len) = dev.get_feature_report(&mut resp) else {
            return QueryResult::IoError;
        };
        if len < 91 {
            return QueryResult::IoError;
        }

        let r = &resp[1..91];
        match r[0] {
            0x02 if r[6] == cmd_class && r[7] == cmd_id => return QueryResult::Ok(r[8], r[9]),
            0x01 => {
                // Busy（通常与雷云并发访问冲突），稍等重读一次
                thread::sleep(Duration::from_millis(100));
            }
            0x03 | 0x04 | 0x05 => return QueryResult::Offline,
            _ => return QueryResult::IoError,
        }
    }
    QueryResult::Offline
}

fn find_razer_device(api: &mut HidApi) -> Option<OpenedRazer> {
    let _ = api.refresh_devices();
    for info in api.device_list() {
        if info.vendor_id() != RAZER_VID {
            continue;
        }
        let Ok(dev) = api.open_path(info.path()) else {
            continue;
        };
        let pid = info.product_id();
        let name = info
            .product_string()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Razer 无线设备 ({pid:04X})"));
        let id = format!("razer:{RAZER_VID:04X}:{pid:04X}");
        for &tx_id in &TX_IDS {
            if matches!(query_command(&dev, tx_id, 0x07, 0x80), QueryResult::Ok(_, _)) {
                return Some(OpenedRazer { dev, tx_id, id, name });
            }
        }
    }
    None
}

fn read_battery(dev: &HidDevice, tx_id: u8) -> BatteryReading {
    let raw_level = match query_command(dev, tx_id, 0x07, 0x80) {
        QueryResult::Ok(_, level) => level,
        QueryResult::Offline => return BatteryReading::Sleeping,
        QueryResult::IoError => return BatteryReading::Disconnected,
    };

    let is_charging = matches!(
        query_command(dev, tx_id, 0x07, 0x84),
        QueryResult::Ok(_, 0x01)
    );

    if raw_level == 0 && !is_charging {
        return BatteryReading::Sleeping;
    }

    let level = ((raw_level as f32 / 255.0) * 100.0).round().min(100.0) as u8;
    BatteryReading::Active { level, is_charging }
}

/// 唤醒后等待接收器同步电量（约 0.8s），若首次仍为休眠态则补查一次
fn read_battery_on_wake(
    dev: &HidDevice,
    tx_id: u8,
    running: &AtomicBool,
) -> BatteryReading {
    thread::sleep(Duration::from_millis(800));
    if !running.load(Ordering::Relaxed) {
        return BatteryReading::Sleeping;
    }

    for attempt in 0..2 {
        match read_battery(dev, tx_id) {
            BatteryReading::Sleeping if attempt == 0 => {
                thread::sleep(Duration::from_millis(600));
                if !running.load(Ordering::Relaxed) {
                    return BatteryReading::Sleeping;
                }
            }
            res => return res,
        }
    }
    BatteryReading::Sleeping
}

/// 轻量鼠标活动检测（无全局 Hook，不影响 8K 回报率）
struct MouseWakeDetector {
    last_pos: Option<(i32, i32)>,
}

impl MouseWakeDetector {
    fn new() -> Self {
        Self {
            last_pos: Self::cursor_pos(),
        }
    }

    fn cursor_pos() -> Option<(i32, i32)> {
        let mut pt = POINT::default();
        unsafe { GetCursorPos(&mut pt).ok()? };
        Some((pt.x, pt.y))
    }

    fn reset(&mut self) {
        self.last_pos = Self::cursor_pos();
    }

    fn has_activity(&mut self) -> bool {
        let cur = Self::cursor_pos();
        let moved = match (self.last_pos, cur) {
            (Some(prev), Some(now)) => prev != now,
            _ => false,
        };
        if cur.is_some() {
            self.last_pos = cur;
        }

        let clicked = unsafe {
            (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0
                || (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0
        };

        moved || clicked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "按需实测本机雷蛇 2.4G/USB 设备电量读取"]
    fn razer_live_probe() {
        let mut api = HidApi::new().expect("init HidApi");
        let mut count = 0usize;
        for info in api.device_list() {
            if info.vendor_id() == RAZER_VID {
                count += 1;
                println!(
                    "Razer HID #{count}: VID={:04X} PID={:04X} iface={} usage_page=0x{:04X} usage=0x{:04X} product={:?}",
                    info.vendor_id(),
                    info.product_id(),
                    info.interface_number(),
                    info.usage_page(),
                    info.usage(),
                    info.product_string(),
                );
            }
        }
        println!("Total Razer HID interfaces: {count}");
        match find_razer_device(&mut api) {
            Some(opened) => {
                println!(
                    "Matched Razer device: {} ({}) with tx_id=0x{:02X}",
                    opened.name, opened.id, opened.tx_id
                );
                match read_battery(&opened.dev, opened.tx_id) {
                    BatteryReading::Active { level, is_charging } => {
                        println!("SUCCESS: level={level}%, is_charging={is_charging}");
                    }
                    BatteryReading::Sleeping => {
                        println!("RESULT: Sleeping (接收器在线但鼠标休眠/未响应)");
                    }
                    BatteryReading::Disconnected => {
                        println!("RESULT: Disconnected (HID 读取失败)");
                    }
                }
            }
            None => {
                println!("No Razer device responded to battery query.");
            }
        }
    }
}