//! 网易云、酷狗未上报系统时间轴时，只读播放组件里的播放时间。
//! 已验证的版本记在适配表里；不在表里的版本，播放时按「随真实时间同步增长」的特征自动找到进度并记住。
use std::{
    ffi::c_void,
    time::{Duration, Instant},
};

use super::music_compat::{self as compat, Item, Support};

type Handle = *mut c_void;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
    fn CloseHandle(handle: Handle) -> i32;
    fn ReadProcessMemory(
        handle: Handle,
        address: usize,
        buffer: *mut c_void,
        size: usize,
        read: *mut usize,
    ) -> i32;
    fn K32EnumProcessModules(
        handle: Handle,
        modules: *mut usize,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn K32GetModuleBaseNameW(handle: Handle, module: usize, name: *mut u16, size: u32) -> u32;
    fn K32GetModuleFileNameExW(handle: Handle, module: usize, name: *mut u16, size: u32) -> u32;
}

struct Process(Handle);
impl Drop for Process {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
impl Process {
    fn open(pid: u32, exe: &str) -> Option<Self> {
        if !super::player_process::image_is(pid, exe) {
            return None;
        }
        let p = Process(unsafe { OpenProcess(0x410, 0, pid) });
        (!p.0.is_null() && name(p.0, 0).eq_ignore_ascii_case(exe)).then_some(p)
    }
}

fn read<const N: usize>(p: Handle, address: usize) -> Option<[u8; N]> {
    let mut bytes = [0; N];
    let mut count = 0;
    (unsafe { ReadProcessMemory(p, address, bytes.as_mut_ptr().cast(), N, &mut count) } != 0
        && count == N)
        .then_some(bytes)
}

fn read_f64(p: Handle, address: usize) -> Option<f64> {
    read::<8>(p, address).map(f64::from_le_bytes)
}

fn read_into(p: Handle, address: usize, buffer: &mut [u8]) -> bool {
    let mut count = 0;
    (unsafe {
        ReadProcessMemory(
            p,
            address,
            buffer.as_mut_ptr().cast(),
            buffer.len(),
            &mut count,
        )
    } != 0)
        && count == buffer.len()
}

fn valid(position: f64, duration: f64) -> bool {
    position.is_finite()
        && duration.is_finite()
        && duration > 0.0
        && duration < 86400.0
        && position >= 0.0
        && position <= duration
}

fn name(p: Handle, module: usize) -> String {
    let mut s = [0u16; 260];
    let n = unsafe { K32GetModuleBaseNameW(p, module, s.as_mut_ptr(), 260) } as usize;
    String::from_utf16_lossy(&s[..n])
}

pub fn timeline(playing: bool) -> Option<(f64, f64)> {
    query(false, playing)
}

pub fn kugou_position(playing: bool) -> Option<f64> {
    query(true, playing).map(|(position, _)| position)
}

fn valid_position(position: f64) -> bool {
    position.is_finite() && (0.0..86400.0).contains(&position)
}

struct Known {
    stamp: u32,
    size: u32,
    position: usize,
    duration: Option<usize>,
}

struct Player {
    exe: &'static str,
    module: &'static str,
    window: &'static str,
    topic: &'static str,
    known: &'static [Known],
}

const KUGOU: Player = Player {
    exe: "KuGou.exe",
    module: "kgplayer.dll",
    window: "kugou_ui",
    topic: "酷狗进度",
    known: &[Known {
        stamp: 0x6ac9ec86,
        size: 4587520,
        position: 0x3949f8,
        duration: None,
    }],
};

const NETEASE: Player = Player {
    exe: "cloudmusic.exe",
    module: "cloudmusic.dll",
    window: "OrpheusBrowserHost",
    topic: "网易云进度",
    known: &[Known {
        stamp: 0x6ad712e1,
        size: 41054208,
        position: 0x21a74d8,
        duration: Some(0x2214778),
    }],
};

fn player(kugou: bool) -> &'static Player {
    if kugou { &KUGOU } else { &NETEASE }
}

fn older_than_table(player: &Player, stamp: u32) -> bool {
    player.known.iter().all(|known| stamp < known.stamp)
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Layout {
    position: usize,
    duration: Option<usize>,
    learned: bool,
}

fn layout_for(player: &Player, stamp: u32, size: u32) -> Option<Layout> {
    if let Some(known) = player
        .known
        .iter()
        .find(|k| k.stamp == stamp && k.size == size)
    {
        return Some(Layout {
            position: known.position,
            duration: known.duration,
            learned: false,
        });
    }
    compat::learned(player.module, stamp, size).map(|position| Layout {
        position,
        duration: None,
        learned: true,
    })
}

#[derive(Clone, Copy)]
struct Found {
    pid: u32,
    base: usize,
    stamp: u32,
    size: u32,
    layout: Layout,
}

#[derive(Default)]
struct Slot {
    found: Option<Found>,
    missed: Option<Instant>,
    rejected: Option<u32>,
    learner: Option<Learner>,
    stuck: Option<(f64, Instant)>,
}

static SLOTS: std::sync::Mutex<[Option<Slot>; 2]> = std::sync::Mutex::new([None, None]);
const REDISCOVER: Duration = Duration::from_secs(3);
const STUCK: Duration = Duration::from_secs(8);

fn query(kugou: bool, playing: bool) -> Option<(f64, f64)> {
    let player = player(kugou);
    let mut slots = SLOTS.lock().unwrap_or_else(|e| e.into_inner());
    let slot = slots[kugou as usize].get_or_insert_with(Slot::default);
    if let Some(found) = slot.found {
        match sample(player, found) {
            Some(value) => {
                if found.layout.learned && invalid_learned(slot, value.map(|v| v.0), playing) {
                    compat::forget(player.module, found.stamp, found.size);
                    super::music_log::state(player.topic, "自动适配的位置已失效，重新适配");
                    slot.found = None;
                    slot.stuck = None;
                    slot.learner = Some(Learner::new(
                        found.pid,
                        found.base,
                        found.stamp,
                        found.size,
                        0,
                    ));
                    return None;
                }
                return value;
            }
            None => {
                slot.found = None;
                slot.stuck = None;
                compat::clear(player.exe, Item::Progress);
            }
        }
    }
    if let Some(mut learner) = slot.learner.take() {
        let Some(p) = Process::open(learner.pid, player.exe) else {
            compat::clear(player.exe, Item::Progress);
            return None;
        };
        match learner.step(&p, playing, Instant::now()) {
            Learn::Pending => {
                slot.learner = Some(learner);
                return None;
            }
            Learn::Found(position) => {
                let (pid, base, stamp, size) =
                    (learner.pid, learner.base, learner.stamp, learner.size);
                compat::remember(player.module, stamp, size, position);
                super::music_log::state(
                    player.topic,
                    &format!(
                        "已自动适配：{} 时间戳{stamp:08x} 大小{size} 进度位置{position:#x}",
                        player.module
                    ),
                );
                compat::set(player.exe, Item::Progress, Support::Learned);
                let found = Found {
                    pid,
                    base,
                    stamp,
                    size,
                    layout: Layout {
                        position,
                        duration: None,
                        learned: true,
                    },
                };
                slot.found = Some(found);
                return sample(player, found).flatten();
            }
            Learn::Failed(reason) => {
                let attempts = learner.attempts + 1;
                if attempts < LEARN_ATTEMPTS {
                    slot.learner = Some(Learner::new(
                        learner.pid,
                        learner.base,
                        learner.stamp,
                        learner.size,
                        attempts,
                    ));
                    return None;
                }
                slot.rejected = Some(learner.pid);
                slot.missed = Some(Instant::now());
                let older = older_than_table(player, learner.stamp);
                let reason = format!(
                    "{} 版本不在适配表里，自动适配失败（{reason}）{}",
                    player.module,
                    if older {
                        "，比已适配的版本旧，提醒用户更新"
                    } else {
                        "，比已适配的版本新，待补适配"
                    }
                );
                super::music_log::state(player.topic, &reason);
                compat::set(player.exe, Item::Progress, Support::Unavailable(reason));
                if older {
                    compat::outdated(player.exe);
                }
                return None;
            }
        }
    }
    if slot.missed.is_some_and(|at| at.elapsed() < REDISCOVER) {
        return None;
    }
    if let Some(pid) = slot.rejected {
        if window_pid(player) == Some(pid) && super::player_process::image_is(pid, player.exe) {
            slot.missed = Some(Instant::now());
            return None;
        }
        slot.rejected = None;
    }
    match discover(player) {
        Ok(found) => {
            slot.found = Some(found);
            slot.missed = None;
            slot.stuck = None;
            let (state, support) = if found.layout.learned {
                ("已自动适配（沿用上次学到的位置），读取内存进度", Support::Learned)
            } else {
                ("已适配，读取内存进度", Support::Ok)
            };
            super::music_log::state(player.topic, state);
            compat::set(player.exe, Item::Progress, support);
            sample(player, found).flatten()
        }
        Err(Miss {
            reason,
            unknown: Some((pid, base, stamp, size)),
        }) => {
            super::music_log::state(player.topic, &format!("{reason}，开始自动适配"));
            compat::set(player.exe, Item::Progress, Support::Learning);
            slot.learner = Some(Learner::new(pid, base, stamp, size, 0));
            None
        }
        Err(Miss {
            reason,
            unknown: None,
        }) => {
            slot.missed = Some(Instant::now());
            super::music_log::state(player.topic, &reason);
            compat::clear(player.exe, Item::Progress);
            None
        }
    }
}

fn invalid_learned(slot: &mut Slot, position: Option<f64>, playing: bool) -> bool {
    let Some(position) = position else {
        return playing;
    };
    if !playing {
        slot.stuck = None;
        return false;
    }
    match slot.stuck {
        Some((value, since)) if (value - position).abs() < 0.01 => since.elapsed() >= STUCK,
        _ => {
            slot.stuck = Some((position, Instant::now()));
            false
        }
    }
}

fn sample(player: &Player, found: Found) -> Option<Option<(f64, f64)>> {
    let p = Process::open(found.pid, player.exe)?;
    let (stamp, size) = pe_identity(p.0, found.base)?;
    if stamp != found.stamp || size != found.size {
        return None;
    }
    let position = read_f64(p.0, found.base + found.layout.position)?;
    let Some(offset) = found.layout.duration else {
        return Some(valid_position(position).then_some((position, 0.0)));
    };
    let duration = read_f64(p.0, found.base + offset)?;
    Some(valid(position, duration).then_some((position, duration)))
}

fn pe_identity(p: Handle, base: usize) -> Option<(u32, u32)> {
    let pe = u32::from_le_bytes(read::<4>(p, base + 60)?) as usize;
    if pe > 4096 {
        return None;
    }
    Some((
        u32::from_le_bytes(read::<4>(p, base + pe + 8)?),
        u32::from_le_bytes(read::<4>(p, base + pe + 80)?),
    ))
}

struct Miss {
    reason: String,
    unknown: Option<(u32, usize, u32, u32)>,
}
impl From<String> for Miss {
    fn from(reason: String) -> Self {
        Self {
            reason,
            unknown: None,
        }
    }
}

fn window_pid(player: &Player) -> Option<u32> {
    use windows::{
        Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId},
        core::{HSTRING, PCWSTR},
    };
    let class = HSTRING::from(player.window);
    let window = unsafe { FindWindowW(&class, PCWSTR::null()) }.ok()?;
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut pid));
    }
    (pid != 0).then_some(pid)
}

fn discover(player: &Player) -> Result<Found, Miss> {
    discover_in(player.exe, player.module, |stamp, size| {
        layout_for(player, stamp, size)
    })
}

fn discover_in(
    process: &str,
    module: &str,
    layout: impl Fn(u32, u32) -> Option<Layout>,
) -> Result<Found, Miss> {
    let mut reason = format!("未找到 {process}");
    for id in super::player_process::pids_named(process) {
        if !super::player_process::image_is(id, process) {
            continue;
        }
        let p = Process(unsafe { OpenProcess(0x410, 0, id) });
        if p.0.is_null() {
            reason = format!("无法读取 {process}（权限不足）");
            continue;
        }
        if !name(p.0, 0).eq_ignore_ascii_case(process) {
            continue;
        }
        let mut modules = [0usize; 1024];
        let mut size = 0;
        if unsafe {
            K32EnumProcessModules(
                p.0,
                modules.as_mut_ptr(),
                std::mem::size_of_val(&modules) as u32,
                &mut size,
            )
        } == 0
        {
            continue;
        }
        reason = format!("{process} 未加载 {module}");
        for &base in modules
            .iter()
            .take(size as usize / std::mem::size_of::<usize>())
        {
            if !name(p.0, base).eq_ignore_ascii_case(module) {
                continue;
            }
            let Some((stamp, image_size)) = pe_identity(p.0, base) else {
                return Err(format!("无法读取 {module} 文件头").into());
            };
            if let Some(layout) = layout(stamp, image_size) {
                return Ok(Found {
                    pid: id,
                    base,
                    stamp,
                    size: image_size,
                    layout,
                });
            }
            let version = module_path(p.0, base)
                .map_or_else(|| "未知".into(), |path| super::music_log::file_version(&path));
            return Err(Miss {
                reason: format!(
                    "{module} 版本不在适配表里：{version} 时间戳{stamp:08x} 大小{image_size}"
                ),
                unknown: Some((id, base, stamp, image_size)),
            });
        }
    }
    Err(reason.into())
}

fn module_path(p: Handle, module: usize) -> Option<String> {
    let mut s = [0u16; 1024];
    let n = unsafe { K32GetModuleFileNameExW(p, module, s.as_mut_ptr(), 1024) } as usize;
    (n > 0).then(|| String::from_utf16_lossy(&s[..n]))
}

const LEARN_ATTEMPTS: u8 = 3;
const LEARN_GAP: Duration = Duration::from_millis(700);
const LEARN_MAX_GAP: Duration = Duration::from_secs(5);
const LEARN_LIMIT: usize = 64 * 1024 * 1024;
const LEARN_ROUNDS: u8 = 3;

enum Learn {
    Pending,
    Found(usize),
    Failed(&'static str),
}

struct Learner {
    pid: u32,
    base: usize,
    stamp: u32,
    size: u32,
    attempts: u8,
    sections: Option<Vec<(usize, usize)>>,
    full: Option<Vec<Vec<u8>>>,
    candidates: Vec<(usize, f64)>,
    last: Option<Instant>,
    rounds: u8,
}

impl Learner {
    fn new(pid: u32, base: usize, stamp: u32, size: u32, attempts: u8) -> Self {
        Self {
            pid,
            base,
            stamp,
            size,
            attempts,
            sections: None,
            full: None,
            candidates: Vec::new(),
            last: None,
            rounds: 0,
        }
    }

    fn reset(&mut self) {
        self.full = None;
        self.candidates.clear();
        self.last = None;
        self.rounds = 0;
    }

    fn step(&mut self, p: &Process, playing: bool, now: Instant) -> Learn {
        if !playing {
            self.reset();
            return Learn::Pending;
        }
        if self
            .last
            .is_some_and(|at| now.duration_since(at) < LEARN_GAP)
        {
            return Learn::Pending;
        }
        if self
            .last
            .is_some_and(|at| now.duration_since(at) > LEARN_MAX_GAP)
        {
            self.reset();
        }
        if self.sections.is_none() {
            match writable_sections(p.0, self.base) {
                Some(sections) if sections.iter().map(|s| s.1).sum::<usize>() <= LEARN_LIMIT => {
                    self.sections = Some(sections)
                }
                Some(_) => return Learn::Failed("组件数据区过大"),
                None => return Learn::Failed("无法读取组件结构"),
            }
        }
        let sections = self.sections.clone().unwrap_or_default();
        let gap = self.last.map(|at| now.duration_since(at).as_secs_f64());
        self.last = Some(now);
        if self.full.is_none() && self.candidates.is_empty() {
            let mut data = Vec::new();
            for &(rva, len) in &sections {
                let mut bytes = vec![0u8; len];
                if !read_into(p.0, self.base + rva, &mut bytes) {
                    bytes.clear();
                }
                data.push(bytes);
            }
            self.full = Some(data);
            return Learn::Pending;
        }
        let Some(gap) = gap else {
            return Learn::Pending;
        };
        if let Some(full) = self.full.take() {
            for (&(rva, len), old) in sections.iter().zip(&full) {
                if old.len() != len {
                    continue;
                }
                let mut new = vec![0u8; len];
                if !read_into(p.0, self.base + rva, &mut new) {
                    continue;
                }
                self.candidates.extend(
                    advancing(old, &new, gap)
                        .into_iter()
                        .map(|(offset, value)| (rva + offset, value)),
                );
                if self.candidates.len() > 4096 {
                    return Learn::Failed("候选过多");
                }
            }
        } else {
            let base = self.base;
            self.candidates.retain_mut(|(offset, value)| {
                let Some(now_value) = read_f64(p.0, base + *offset) else {
                    return false;
                };
                let ok = advanced(*value, now_value, gap);
                *value = now_value;
                ok
            });
        }
        self.rounds += 1;
        decide(&self.candidates, self.rounds)
    }
}

fn advanced(old: f64, new: f64, gap: f64) -> bool {
    let tolerance = 0.35 + gap * 0.1;
    old.is_finite()
        && new.is_finite()
        && (0.0..3600.0).contains(&old)
        && (0.0..3600.0).contains(&new)
        && (new - old - gap).abs() <= tolerance
}

fn advancing(old: &[u8], new: &[u8], gap: f64) -> Vec<(usize, f64)> {
    old.chunks_exact(8)
        .zip(new.chunks_exact(8))
        .enumerate()
        .filter_map(|(i, (a, b))| {
            let (a, b) = (
                f64::from_le_bytes(a.try_into().ok()?),
                f64::from_le_bytes(b.try_into().ok()?),
            );
            advanced(a, b, gap).then_some((i * 8, b))
        })
        .collect()
}

fn decide(candidates: &[(usize, f64)], rounds: u8) -> Learn {
    if candidates.is_empty() {
        return Learn::Failed("没有找到随播放增长的读数");
    }
    if rounds < LEARN_ROUNDS {
        return Learn::Pending;
    }
    if candidates.len() > 8 {
        return Learn::Failed("随播放增长的读数太多，无法确定");
    }
    let low = candidates.iter().map(|(_, v)| *v).fold(f64::MAX, f64::min);
    Learn::Found(
        candidates
            .iter()
            .filter(|(_, v)| *v - low <= 0.5)
            .map(|(offset, _)| *offset)
            .min()
            .unwrap_or_default(),
    )
}

fn writable_sections(p: Handle, base: usize) -> Option<Vec<(usize, usize)>> {
    let pe = u32::from_le_bytes(read::<4>(p, base + 60)?) as usize;
    if pe > 4096 {
        return None;
    }
    let count = u16::from_le_bytes(read::<2>(p, base + pe + 6)?) as usize;
    let optional = u16::from_le_bytes(read::<2>(p, base + pe + 20)?) as usize;
    if count > 96 {
        return None;
    }
    let table = base + pe + 24 + optional;
    let mut sections = Vec::new();
    for i in 0..count {
        let header = read::<40>(p, table + i * 40)?;
        let size = u32::from_le_bytes(header[8..12].try_into().ok()?) as usize;
        let rva = u32::from_le_bytes(header[12..16].try_into().ok()?) as usize;
        let flags = u32::from_le_bytes(header[36..40].try_into().ok()?);
        if flags & 0x8000_0000 != 0 && size > 0 {
            sections.push((rva, (size + 7) & !7));
        }
    }
    Some(sections)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_rows_and_learned_offsets_both_resolve_a_layout() {
        assert_eq!(
            layout_for(&KUGOU, 0x6ac9ec86, 4587520),
            Some(Layout {
                position: 0x3949f8,
                duration: None,
                learned: false
            })
        );
        assert_eq!(
            layout_for(&NETEASE, 0x6ad712e1, 41054208)
                .unwrap()
                .duration,
            Some(0x2214778)
        );
        assert_eq!(layout_for(&KUGOU, 1, 2), None);
        compat::remember("kgplayer.dll", 1, 2, 0x40);
        assert_eq!(
            layout_for(&KUGOU, 1, 2),
            Some(Layout {
                position: 0x40,
                duration: None,
                learned: true
            })
        );
        compat::forget("kgplayer.dll", 1, 2);
    }

    #[test]
    fn learning_decides_after_consistent_rounds() {
        assert!(matches!(decide(&[], 1), Learn::Failed(_)));
        assert!(matches!(decide(&[(16, 10.0)], 2), Learn::Pending));
        assert!(matches!(
            decide(&[(32, 10.0), (16, 10.2)], 3),
            Learn::Found(16)
        ));
        assert!(matches!(
            decide(&[(0x3949f0, 162.9), (0x3949f8, 154.2)], 3),
            Learn::Found(0x3949f8)
        ));
    }
}
