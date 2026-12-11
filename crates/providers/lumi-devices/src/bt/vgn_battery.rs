use hidapi::{HidApi, HidDevice};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

pub const VGN_VID: u16 = 0x391D;
// 优先匹配实机抓到的 0x2A03，同时保留 V98Pro V4 同系 2.4G / 有线 PID
pub const VGN_PIDS: [u16; 6] = [0x2A03, 0x2A04, 0x2A0A, 0x200B, 0x200C, 0x201C];
pub const VGN_WIRED_PIDS: [u16; 3] = [0x200B, 0x200C, 0x201C];

const REPORT_ID: u8 = 0x09;
const CMD_GET_BATTERY: u8 = 0x87;

// 按实机 6 字节帧头结构准备两种只读 0x87 查询头自动探测
const BATTERY_QUERIES: [[u8; 6]; 2] = [
    [CMD_GET_BATTERY, 0x00, 0x00, 0x00, 0x00, 0x00],
    [CMD_GET_BATTERY, 0x00, 0x00, 0x01, 0x00, 0x00],
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VgnBatteryState {
    pub level: u8,         // 0..=100
    pub is_charging: bool,
    pub is_sleeping: bool, // 接收器在线但键盘休眠或关机
    pub is_wired: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VgnDeviceSnapshot {
    pub id: String,
    pub name: String,
    pub state: VgnBatteryState,
}

struct OpenedVgn {
    dev: HidDevice,
    query_hdr: [u8; 6],
    is_wired: bool,
    id: String,
    name: String,
}

enum ReadResult {
    Active { level: u8, is_charging: bool },
    Sleeping,
    Disconnected,
}

pub struct VgnBatteryMonitor {
    running: Arc<AtomicBool>,
    refresh: Arc<AtomicBool>,
}

impl VgnBatteryMonitor {
    /// 启动后台监听线程，仅在电量、充电、休眠或连接状态变化时触发回调
    pub fn start<F>(interval: Duration, mut on_change: F) -> Self
    where
        F: FnMut(Option<VgnDeviceSnapshot>) + Send + 'static,
    {
        let running = Arc::new(AtomicBool::new(true));
        let refresh = Arc::new(AtomicBool::new(false));
        let flag = running.clone();
        let refresh_flag = refresh.clone();

        let _ = thread::Builder::new().name("aether-vgn-battery".into()).spawn(move || {
            let Ok(mut api) = HidApi::new() else {
                return;
            };

            let mut cached: Option<OpenedVgn> = None;
            let mut last_state: Option<VgnDeviceSnapshot> = None;

            while flag.load(Ordering::Relaxed) {
                let forced = refresh_flag.swap(false, Ordering::Relaxed);
                if cached.is_none() {
                    cached = find_vgn_device(&mut api);
                }

                if let Some(ref opened) = cached {
                    match read_battery(&opened.dev, &opened.query_hdr) {
                        ReadResult::Active { level, is_charging } => {
                            let next = VgnDeviceSnapshot {
                                id: opened.id.clone(),
                                name: opened.name.clone(),
                                state: VgnBatteryState {
                                    level,
                                    is_charging,
                                    is_sleeping: false,
                                    is_wired: opened.is_wired,
                                },
                            };
                            if forced || last_state.as_ref() != Some(&next) {
                                last_state = Some(next.clone());
                                on_change(Some(next));
                            }
                        }
                        ReadResult::Sleeping => {
                            if let Some(prev) = last_state.as_ref() {
                                let next = VgnDeviceSnapshot {
                                    state: VgnBatteryState {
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
                        ReadResult::Disconnected => {
                            cached = None;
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
                let step = Duration::from_millis(250);
                let mut waited = Duration::ZERO;
                while waited < wait_total && flag.load(Ordering::Relaxed) {
                    if refresh_flag.load(Ordering::Relaxed) {
                        break;
                    }
                    thread::sleep(step);
                    waited += step;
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

impl Drop for VgnBatteryMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

/// 实机验证校验和：0xFF - ((rid + sum(body[0..62])) & 0xFF)
fn calc_checksum(rid: u8, body62: &[u8]) -> u8 {
    let mut sum = rid;
    for &b in body62 {
        sum = sum.wrapping_add(b);
    }
    0xFFu8.wrapping_sub(sum)
}

/// 构造 64 字节 Output Report：buf[0]=0x09, buf[1..63]=62B body, buf[63]=checksum
fn build_packet(header: &[u8; 6]) -> [u8; 64] {
    let mut buf = [0u8; 64];
    buf[0] = REPORT_ID;
    buf[1..7].copy_from_slice(header);
    buf[63] = calc_checksum(REPORT_ID, &buf[1..63]);
    buf
}

/// 清空缓冲区中残留的异步包（如 fe 02 ...）
fn drain_input(dev: &HidDevice) {
    let mut junk = [0u8; 64];
    for _ in 0..8 {
        match dev.read_timeout(&mut junk, 5) {
            Ok(n) if n > 0 => continue,
            _ => break,
        }
    }
}

/// 发送一次 0x87 电量查询并校验回包
fn read_battery(dev: &HidDevice, header: &[u8; 6]) -> ReadResult {
    drain_input(dev);

    let packet = build_packet(header);
    if dev.write(&packet).is_err() {
        return ReadResult::Disconnected;
    }

    let deadline = Instant::now() + Duration::from_millis(450);
    let mut resp = [0u8; 64];

    while Instant::now() < deadline {
        let remain = deadline
            .saturating_duration_since(Instant::now())
            .as_millis() as i32;
        let Ok(len) = dev.read_timeout(&mut resp, remain.max(20)) else {
            return ReadResult::Disconnected;
        };
        if len == 0 {
            continue;
        }

        // Windows 下带 Report ID 的回包为 64 字节（resp[0] == 0x09，body 为 resp[1..64]）
        let body = if len == 64 && resp[0] == REPORT_ID {
            &resp[1..64]
        } else if len == 63 {
            &resp[0..63]
        } else {
            continue;
        };

        // 校验尾字节，过滤残包
        if calc_checksum(REPORT_ID, &body[0..62]) != body[62] {
            continue;
        }

        // 跳过 0xFE / 0x98 / 0x94 等异步事件推送包
        if matches!(body[0], 0xFE | 0x98 | 0x94) {
            continue;
        }

        if body[0] == CMD_GET_BATTERY {
            // body[0..6] 为 6 字节头，业务负载从 body[6] 开始
            let level = body[6];
            let is_charging = ((body[7] >> 4) & 0x0F) != 0;

            if level == 0 && !is_charging {
                return ReadResult::Sleeping;
            }
            if level <= 100 {
                return ReadResult::Active { level, is_charging };
            }
        }
    }

    ReadResult::Sleeping
}

/// 自动定位 391D:2A03 支持 rid=0x09 的厂商 HID 接口并探测有效查询头
fn find_vgn_device(api: &mut HidApi) -> Option<OpenedVgn> {
    let _ = api.refresh_devices();

    let mut candidates: Vec<_> = api
        .device_list()
        .filter(|info| {
            info.vendor_id() == VGN_VID
                && VGN_PIDS.contains(&info.product_id())
                && info.usage_page() >= 0xFF00
        })
        .collect();

    // 优先尝试常见厂商控制通道
    candidates.sort_by_key(|info| match (info.usage_page(), info.usage()) {
        (0xFF60, 0x0061) => 0,
        (0xFF02, 0x0002) => 1,
        _ => 2,
    });

    for info in candidates {
        let pid = info.product_id();
        let is_wired = VGN_WIRED_PIDS.contains(&pid);
        let Ok(dev) = api.open_path(info.path()) else {
            continue;
        };
        let name = info
            .product_string()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("VGN 无线键盘 ({pid:04X})"));
        let id = format!("vgn:{VGN_VID:04X}:{pid:04X}");
        for &hdr in &BATTERY_QUERIES {
            if matches!(read_battery(&dev, &hdr), ReadResult::Active { .. }) {
                return Some(OpenedVgn {
                    dev,
                    query_hdr: hdr,
                    is_wired,
                    id,
                    name,
                });
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "按需实测本机 VGN 391D 系列键盘电量读取"]
    fn vgn_live_probe() {
        let mut api = HidApi::new().expect("init HidApi");
        let mut count = 0usize;
        for info in api.device_list() {
            if info.vendor_id() == VGN_VID {
                count += 1;
                println!(
                    "VGN HID #{count}: VID={:04X} PID={:04X} iface={} usage_page=0x{:04X} usage=0x{:04X} product={:?}",
                    info.vendor_id(),
                    info.product_id(),
                    info.interface_number(),
                    info.usage_page(),
                    info.usage(),
                    info.product_string(),
                );
            }
        }
        println!("Total VGN HID interfaces: {count}");
        match find_vgn_device(&mut api) {
            Some(opened) => {
                println!(
                    "Matched VGN device: {} ({}) wired={}",
                    opened.name, opened.id, opened.is_wired
                );
                match read_battery(&opened.dev, &opened.query_hdr) {
                    ReadResult::Active { level, is_charging } => {
                        println!("SUCCESS: level={level}%, is_charging={is_charging}");
                    }
                    ReadResult::Sleeping => {
                        println!("RESULT: Sleeping");
                    }
                    ReadResult::Disconnected => {
                        println!("RESULT: Disconnected");
                    }
                }
            }
            None => {
                println!("No VGN 391D device responded to battery query.");
            }
        }
    }
}