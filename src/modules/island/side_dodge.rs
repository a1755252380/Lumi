use std::{
    collections::HashSet,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use lumi_core::{
    config::RobotCompanionStyle,
    expressions::Expression,
};
use lumi_island::RobotMood;
use serde::Deserialize;
use windows::Win32::{
    Foundation::{BOOL, HWND, LPARAM, RECT},
    UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetWindowRect, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible,
    },
};

const SIDE_PROXIMITY_PX: i32 = 42;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum DodgeSide {
    #[default]
    None,
    Left,
    Right,
    Both,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct DodgePhaseSpec {
    #[serde(default, alias = "start_ms")]
    pub enter_ms: u64,
    #[serde(default)]
    pub state_id: String,
    #[serde(default)]
    pub expression: Option<String>,
    #[serde(default, alias = "gesture")]
    pub hand_pose: String,
    #[serde(default)]
    pub fx: String,
    #[serde(default)]
    pub eye_offset: [f32; 2],
    #[serde(default)]
    pub body_shift: [f32; 2],
    #[serde(default)]
    pub base_offset_x: f32,
    #[serde(default)]
    pub scale_x: Option<f32>,
    #[serde(default)]
    pub scale_y: Option<f32>,
    #[serde(default)]
    pub base_tilt_deg: f32,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct DodgeScriptSpec {
    pub script_id: String,
    #[serde(default, alias = "name")]
    pub script_name: String,
    #[serde(default)]
    pub mirror_by_side: bool,
    #[serde(default, alias = "timeline")]
    pub phases: Vec<DodgePhaseSpec>,
    #[serde(default)]
    pub dwell_pool: Vec<DodgePhaseSpec>,
    #[serde(default)]
    pub dwell_start_ms: Option<u64>,
    #[serde(default)]
    pub dwell_swap_interval_ms: Option<u64>,
    #[serde(default, alias = "exit_relief")]
    pub leave_phase: Option<DodgePhaseSpec>,
    #[serde(default)]
    pub exit_relief_ms: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct BundleEntry {
    #[serde(default)]
    name: String,
    #[serde(default)]
    timeline: Vec<DodgePhaseSpec>,
    #[serde(default)]
    dwell_pool: Vec<DodgePhaseSpec>,
}

#[derive(Debug, Deserialize)]
struct DodgeBundleSpec {
    #[serde(default)]
    exit_relief_ms: Option<u64>,
    #[serde(default)]
    dwell_start_ms: Option<u64>,
    #[serde(default)]
    dwell_swap_interval_ms: Option<u64>,
    #[serde(default)]
    exit_relief: Option<DodgePhaseSpec>,
    scripts: std::collections::BTreeMap<String, BundleEntry>,
}

#[derive(Default)]
pub(crate) struct DodgeOutput {
    pub mood: Option<RobotMood>,
    pub reaction: Option<(Expression, f32)>,
}

pub(crate) struct SideDodge {
    scripts: Vec<DodgeScriptSpec>,
    initialized: bool,
    active_side: DodgeSide,
    active_script: Option<usize>,
    last_single_script: Option<usize>,
    entered_at: Option<Instant>,
    rng_state: u64,
    dwell_seed: usize,
}

impl Default for SideDodge {
    fn default() -> Self {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0x9e37_79b9_7f4a_7c15, |d| d.as_nanos() as u64)
            | 1;
        Self {
            scripts: Vec::new(),
            initialized: false,
            active_side: DodgeSide::None,
            active_script: None,
            last_single_script: None,
            entered_at: None,
            rng_state: seed,
            dwell_seed: 0,
        }
    }
}

impl SideDodge {
    /// 检测当前侧边窗口靠近方向，供统一 [`TimelineContext`] 消费。
    pub(crate) fn detect_avoidance_side(
        island_bounds: Option<RECT>,
    ) -> super::timeline_registry::AvoidanceSide {
        match island_bounds.map_or(DodgeSide::None, detect_dodge_side) {
            DodgeSide::None => super::timeline_registry::AvoidanceSide::None,
            DodgeSide::Left => super::timeline_registry::AvoidanceSide::Left,
            DodgeSide::Right => super::timeline_registry::AvoidanceSide::Right,
            DodgeSide::Both => super::timeline_registry::AvoidanceSide::Both,
        }
    }

    pub(crate) fn poll(
        &mut self,
        island_bounds: Option<RECT>,
        style: RobotCompanionStyle,
    ) -> DodgeOutput {
        if style == RobotCompanionStyle::Quiet {
            self.active_side = DodgeSide::None;
            self.active_script = None;
            self.entered_at = None;
            return DodgeOutput::default();
        }
        let now = Instant::now();
        if !self.initialized {
            self.load_builtin_scripts();
            self.initialized = true;
        }
        if self.scripts.is_empty() {
            return DodgeOutput::default();
        }
        let side = island_bounds.map_or(DodgeSide::None, detect_dodge_side);
        self.step(now, side)
    }

    fn next_rand(&mut self) -> usize {
        // Lightweight xorshift64* for zero-dependency script/dwell randomization
        let mut x = self.rng_state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng_state = x;
        (x.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 32) as usize
    }

    fn load_builtin_scripts(&mut self) {
        let mut loaded = Vec::new();
        let mut seen = HashSet::new();
        for &(_id, raw) in super::side_dodge_scripts::BUILTIN_SCRIPTS {
            parse_json_scripts(raw, &mut seen, &mut loaded);
        }
        self.scripts = loaded;
        self.active_script = None;
        self.last_single_script = None;
    }

    fn pick_script(&mut self, side: DodgeSide) -> Option<usize> {
        if self.scripts.is_empty() {
            return None;
        }
        let is_both_script = |s: &DodgeScriptSpec| {
            let id = s.script_id.to_ascii_lowercase();
            id.contains("both") || id.contains("sandwich")
        };
        let matching: Vec<usize> = self
            .scripts
            .iter()
            .enumerate()
            .filter(|(_, s)| match side {
                DodgeSide::Both => is_both_script(s),
                DodgeSide::Left | DodgeSide::Right => !is_both_script(s),
                DodgeSide::None => false,
            })
            .map(|(idx, _)| idx)
            .collect();
        let pool: Vec<usize> = if !matching.is_empty() {
            matching
        } else {
            (0..self.scripts.len()).collect()
        };
        self.dwell_seed = self.next_rand();
        if pool.len() == 1 {
            let chosen = pool[0];
            if side != DodgeSide::Both {
                self.last_single_script = Some(chosen);
            }
            return Some(chosen);
        }
        let mut chosen = pool[self.next_rand() % pool.len()];
        if side != DodgeSide::Both && Some(chosen) == self.last_single_script {
            let pos = pool.iter().position(|&idx| idx == chosen).unwrap_or(0);
            chosen = pool[(pos + 1) % pool.len()];
        }
        if side != DodgeSide::Both {
            self.last_single_script = Some(chosen);
        }
        Some(chosen)
    }

    fn step(&mut self, now: Instant, side: DodgeSide) -> DodgeOutput {
        let prev_side = self.active_side;
        if side == DodgeSide::None {
            let mut output = DodgeOutput::default();
            if prev_side != DodgeSide::None {
                let (leave_expr, relief_secs) = self
                    .active_script
                    .and_then(|idx| self.scripts.get(idx))
                    .map(|script| {
                        let expr = script
                            .leave_phase
                            .as_ref()
                            .map(phase_to_expression)
                            .unwrap_or(Expression::Happy);
                        let secs = script
                            .exit_relief_ms
                            .map_or(2.0, |ms| (ms as f32 / 1000.0).clamp(0.8, 3.5));
                        (expr, secs)
                    })
                    .unwrap_or((Expression::Happy, 2.0));
                output.reaction = Some((leave_expr, relief_secs));
            }
            self.active_side = DodgeSide::None;
            self.active_script = None;
            self.entered_at = None;
            return output;
        }

        if prev_side == DodgeSide::None
            || (side == DodgeSide::Both && prev_side != DodgeSide::Both)
            || (side != DodgeSide::Both && prev_side == DodgeSide::Both)
        {
            self.active_script = self.pick_script(side);
            self.entered_at = Some(now);
        }
        self.active_side = side;

        let Some(script) = self.active_script.and_then(|idx| self.scripts.get(idx)) else {
            return DodgeOutput::default();
        };
        let dwell_ms = self
            .entered_at
            .map_or(0, |at| now.saturating_duration_since(at).as_millis() as u64);
        let phase = resolve_phase(script, dwell_ms, self.dwell_seed);
        DodgeOutput {
            mood: phase.map(|p| RobotMood::Face(phase_to_expression(p))),
            reaction: None,
        }
    }
}

fn parse_json_scripts(raw: &str, seen: &mut HashSet<String>, out: &mut Vec<DodgeScriptSpec>) {
    // 1. Try single-script format
    if let Ok(mut spec) = serde_json::from_str::<DodgeScriptSpec>(raw)
        && !spec.script_id.trim().is_empty()
        && !spec.phases.is_empty()
    {
        if seen.insert(spec.script_id.clone()) {
            spec.phases.sort_by_key(|p| p.enter_ms);
            out.push(spec);
        }
        return;
    }
    // 2. Try multi-script bundle format (`{ "scripts": { "shy": { ... }, ... } }`)
    if let Ok(bundle) = serde_json::from_str::<DodgeBundleSpec>(raw) {
        for (id, entry) in bundle.scripts {
            if id.trim().is_empty() || entry.timeline.is_empty() {
                continue;
            }
            if seen.insert(id.clone()) {
                let mut phases = entry.timeline;
                phases.sort_by_key(|p| p.enter_ms);
                out.push(DodgeScriptSpec {
                    script_id: id,
                    script_name: entry.name,
                    mirror_by_side: true,
                    phases,
                    dwell_pool: entry.dwell_pool,
                    dwell_start_ms: bundle.dwell_start_ms,
                    dwell_swap_interval_ms: bundle.dwell_swap_interval_ms,
                    leave_phase: bundle.exit_relief.clone(),
                    exit_relief_ms: bundle.exit_relief_ms,
                });
            }
        }
    }
}

fn resolve_phase(script: &DodgeScriptSpec, dwell_ms: u64, dwell_seed: usize) -> Option<&DodgePhaseSpec> {
    if !script.dwell_pool.is_empty() {
        let start = script.dwell_start_ms.unwrap_or(5000);
        if dwell_ms >= start {
            let interval = script.dwell_swap_interval_ms.unwrap_or(3200).max(500);
            let slot = ((dwell_ms - start) / interval) as usize;
            let idx = (slot + dwell_seed) % script.dwell_pool.len();
            return script.dwell_pool.get(idx);
        }
    }
    script
        .phases
        .iter()
        .rev()
        .find(|phase| dwell_ms >= phase.enter_ms)
        .or_else(|| script.phases.first())
}

fn phase_to_expression(phase: &DodgePhaseSpec) -> Expression {
    if let Some(name) = phase.expression.as_deref() {
        if let Some(expr) = parse_expression_name(name) {
            return expr;
        }
        if let Some(expr) = keyword_to_expression(&name.to_ascii_lowercase()) {
            return expr;
        }
    }
    let combined = format!(
        "{} {} {}",
        phase.state_id.to_ascii_lowercase(),
        phase.fx.to_ascii_lowercase(),
        phase.hand_pose.to_ascii_lowercase()
    );
    keyword_to_expression(&combined).unwrap_or(Expression::Peek)
}

fn keyword_to_expression(text: &str) -> Option<Expression> {
    if text.contains("freedom") || text.contains("relief") || text.contains("happy") || text.contains("wave") {
        Some(Expression::Happy)
    } else if text.contains("yawn") {
        Some(Expression::Yawn)
    } else if text.contains("flat") || text.contains("zzz") || text.contains("sleep") {
        Some(Expression::Sleepy)
    } else if text.contains("dizzy") {
        Some(Expression::Dizzy)
    } else if text.contains("sad") || text.contains("give_up") || text.contains("sigh") {
        Some(Expression::Sad)
    } else if text.contains("angry")
        || text.contains("anger")
        || text.contains("frown")
        || text.contains("hmph")
        || text.contains("annoyed")
        || text.contains("struggle")
        || text.contains("push_effort")
        || text.contains("tsundere")
        || text.contains("steam")
    {
        Some(Expression::Angry)
    } else if text.contains("sparkle") || text.contains("done") {
        Some(Expression::Done)
    } else if text.contains("think") || text.contains("read_scan") || text.contains("question") {
        Some(Expression::Thinking)
    } else if text.contains("surrender") || text.contains("hands_up") || text.contains("sweat") || text.contains("squish") {
        Some(Expression::LowAlert)
    } else if text.contains("dumpling") || text.contains("shy") || text.contains("blush") || text.contains("look_away") {
        Some(Expression::Shy)
    } else if text.contains("panic") || text.contains("alert") || text.contains("shock") {
        Some(Expression::Shocked)
    } else if text.contains("love") || text.contains("heart") {
        Some(Expression::Love)
    } else if text.contains("wink") {
        Some(Expression::Wink)
    } else if text.contains("curious") || text.contains("peek") || text.contains("glance") || text.contains("fan") {
        Some(Expression::Peek)
    } else {
        None
    }
}

fn parse_expression_name(name: &str) -> Option<Expression> {
    match name.trim().to_ascii_lowercase().as_str() {
        "idle" => Some(Expression::Idle),
        "happy" => Some(Expression::Happy),
        "shy" => Some(Expression::Shy),
        "sleepy" => Some(Expression::Sleepy),
        "peek" => Some(Expression::Peek),
        "sad" => Some(Expression::Sad),
        "dizzy" => Some(Expression::Dizzy),
        "angry" => Some(Expression::Angry),
        "vibing" => Some(Expression::Vibing),
        "singing" => Some(Expression::Singing),
        "thinking" => Some(Expression::Thinking),
        "working" => Some(Expression::Working),
        "done" => Some(Expression::Done),
        "error" => Some(Expression::Error),
        "money" => Some(Expression::Money),
        "slacking" => Some(Expression::Slacking),
        "offwork" => Some(Expression::Offwork),
        "sunny" => Some(Expression::Sunny),
        "rainy" => Some(Expression::Rainy),
        "cold" => Some(Expression::Cold),
        "charging" => Some(Expression::Charging),
        "lowalert" | "low_alert" => Some(Expression::LowAlert),
        "dropready" | "drop_ready" => Some(Expression::DropReady),
        "notify" => Some(Expression::Notify),
        "yawn" => Some(Expression::Yawn),
        "watching" => Some(Expression::Watching),
        "stretch" => Some(Expression::Stretch),
        "daydream" => Some(Expression::Daydream),
        "wink" => Some(Expression::Wink),
        "love" => Some(Expression::Love),
        "shocked" => Some(Expression::Shocked),
        "smug" => Some(Expression::Smug),
        _ => None,
    }
}

fn detect_dodge_side(island: RECT) -> DodgeSide {
    struct Probe {
        island: RECT,
        own_pid: u32,
        left: bool,
        right: bool,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let probe = unsafe { &mut *(lparam.0 as *mut Probe) };
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() || unsafe { IsIconic(hwnd) }.as_bool() {
            return BOOL(1);
        }
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == probe.own_pid {
            return BOOL(1);
        }
        let mut class_buf = [0u16; 64];
        let len = unsafe { GetClassNameW(hwnd, &mut class_buf) } as usize;
        let class = &class_buf[..len];
        let is_shell = ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"]
            .into_iter()
            .any(|name| class.iter().copied().eq(name.encode_utf16()));
        if is_shell {
            return BOOL(1);
        }
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() {
            return BOOL(1);
        }
        let w = rect.right - rect.left;
        let h = rect.bottom - rect.top;
        if w < 120 || h < 80 {
            return BOOL(1);
        }
        let overlaps_y = rect.top <= probe.island.bottom + 8 && rect.bottom >= probe.island.top;
        if !overlaps_y {
            return BOOL(1);
        }
        if rect.right >= probe.island.left - SIDE_PROXIMITY_PX
            && rect.right <= probe.island.left + 24
            && rect.left < probe.island.left
        {
            probe.left = true;
        }
        if rect.left <= probe.island.right + SIDE_PROXIMITY_PX
            && rect.left >= probe.island.right - 24
            && rect.right > probe.island.right
        {
            probe.right = true;
        }
        BOOL(1)
    }

    let mut probe = Probe {
        island,
        own_pid: std::process::id(),
        left: false,
        right: false,
    };
    let _ = unsafe { EnumWindows(Some(enum_proc), LPARAM(&mut probe as *mut Probe as isize)) };
    match (probe.left, probe.right) {
        (true, true) => DodgeSide::Both,
        (true, false) => DodgeSide::Left,
        (false, true) => DodgeSide::Right,
        (false, false) => DodgeSide::None,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;
    use super::*;

    #[test]
    fn sandwich_both_json_timeline_progresses_and_leaves() {
        let json = r#"{
            "script_id": "sandwich_both",
            "script_name": "剧本4 · 双侧夹击彩蛋",
            "mirror_by_side": true,
            "phases": [
                { "enter_ms": 0, "state_id": "both_panicked", "hand_pose": "guard_front", "fx": "alert_wisp" },
                { "enter_ms": 3500, "state_id": "both_dumpling", "hand_pose": "guard_front", "fx": "sweat" },
                { "enter_ms": 9500, "state_id": "both_surrender", "hand_pose": "hands_up", "fx": "sweat" },
                { "enter_ms": 16000, "state_id": "both_flat", "hand_pose": "idle_rest", "fx": "zzz" }
            ],
            "leave_phase": { "state_id": "both_freedom", "hand_pose": "wave_both", "fx": "relief_puff" }
        }"#;
        let mut seen = HashSet::new();
        let mut scripts = Vec::new();
        parse_json_scripts(json, &mut seen, &mut scripts);
        let mut dodge = SideDodge {
            scripts,
            initialized: true,
            ..Default::default()
        };
        let start = Instant::now();
        assert_eq!(dodge.step(start, DodgeSide::Both).mood, Some(RobotMood::Face(Expression::Shocked)));
        assert_eq!(dodge.step(start + Duration::from_millis(3600), DodgeSide::Both).mood, Some(RobotMood::Face(Expression::LowAlert)));
        assert_eq!(dodge.step(start + Duration::from_millis(9600), DodgeSide::Both).mood, Some(RobotMood::Face(Expression::LowAlert)));
        assert_eq!(dodge.step(start + Duration::from_millis(16100), DodgeSide::Both).mood, Some(RobotMood::Face(Expression::Sleepy)));
        assert_eq!(dodge.step(start + Duration::from_millis(17000), DodgeSide::None).reaction.map(|(e, _)| e), Some(Expression::Happy));
    }

    #[test]
    fn bundle_json_parses_all_scripts_and_runs_dwell_pool_without_repeating_single_script() {
        let bundle_json = r#"{
            "version": "1.0",
            "exit_relief_ms": 900,
            "dwell_start_ms": 5000,
            "dwell_swap_interval_ms": 3200,
            "exit_relief": { "expression": "pop_relief", "gesture": "wipe_brow", "fx": "sigh" },
            "scripts": {
                "shy": {
                    "name": "社恐小可爱",
                    "timeline": [
                        { "start_ms": 0, "expression": "side_glance", "fx": "question" },
                        { "start_ms": 600, "expression": "shy_shrink", "fx": "sweat" }
                    ],
                    "dwell_pool": [
                        { "expression": "tremble_shy", "fx": "sweat" },
                        { "expression": "look_away", "fx": "none" }
                    ]
                },
                "curious": {
                    "name": "爱凑热闹",
                    "timeline": [
                        { "start_ms": 0, "expression": "sparkle_eye", "fx": "sparkle" }
                    ],
                    "dwell_pool": [
                        { "expression": "yawn_sleepy", "fx": "zzz" }
                    ]
                }
            }
        }"#;
        let mut seen = HashSet::new();
        let mut scripts = Vec::new();
        parse_json_scripts(bundle_json, &mut seen, &mut scripts);
        assert_eq!(scripts.len(), 2);
        let mut dodge = SideDodge {
            scripts,
            initialized: true,
            ..Default::default()
        };
        let start = Instant::now();
        dodge.step(start, DodgeSide::Right);
        let first = dodge.active_script.unwrap();
        // Enter dwell pool at >= 5000ms
        assert!(dodge.step(start + Duration::from_millis(5200), DodgeSide::Right).mood.is_some());
        // Leave -> exit relief
        assert_eq!(dodge.step(start + Duration::from_millis(6000), DodgeSide::None).reaction.map(|(e, _)| e), Some(Expression::Happy));
        // Second single-side trigger avoids picking the exact same script back-to-back
        dodge.step(start + Duration::from_millis(7000), DodgeSide::Left);
        assert_ne!(dodge.active_script.unwrap(), first);
    }
}
