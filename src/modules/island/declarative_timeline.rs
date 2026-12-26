//! `.timeline.json` 声明式事件线通用运行时引擎（对齐 `docs/features/TIMELINE_SPEC.md` v1）。
//!
//! 支持全部 5 种标准互动形态：
//! - `state_takeover`（状态接管型）
//! - `event_pulse`（事件脉冲 / 瞬时响应型）
//! - `multi_stage`（阶段递进 / 阶梯时间线型）
//! - `combo_gesture`（连击 / 指针手势互动型）
//! - `scheduled_pool`（时段节律 / 加权随机池型）

#![allow(dead_code)]

use std::borrow::Cow;
use std::collections::HashMap;

use lumi_core::config::RobotCompanionStyle;
use serde::Deserialize;
use serde_json::Value;

use super::timeline_registry::{
    FacingPolicy, IslandTimeline, TimelineContext, TimelineDirective, expression_to_snake,
    parse_facing, parse_priority,
};

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct ActionNode {
    pub expression: String,
    #[serde(default)]
    pub gesture: Option<String>,
    #[serde(default)]
    pub fx: Option<String>,
    #[serde(default)]
    pub facing: Option<String>,
    #[serde(default)]
    pub priority: Option<String>,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub bubbles: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub(crate) enum ConditionSpec {
    All { all: Vec<ConditionSpec> },
    Any { any: Vec<ConditionSpec> },
    Not { not: Box<ConditionSpec> },
    Leaf(LeafCondition),
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct LeafCondition {
    pub signal: String,
    pub op: String,
    #[serde(default)]
    pub value: Option<Value>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct PulseCaseSpec {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub priority: Option<String>,
    #[serde(default)]
    pub cooldown_ms: Option<u64>,
    pub when: ConditionSpec,
    pub action: ActionNode,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct MetricSpec {
    pub signal: String,
    #[serde(default)]
    pub unit: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct MultiStageItem {
    pub at: f64,
    #[serde(default)]
    pub once: bool,
    pub action: ActionNode,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct MultiStageExit {
    #[serde(default)]
    pub min_reached_at: f64,
    pub action: ActionNode,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct RepeatAfterSpec {
    pub start_at: f64,
    pub interval: f64,
    pub actions: Vec<ActionNode>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct ComboOverrideSpec {
    #[serde(default)]
    pub allowed_styles: Vec<String>,
    #[serde(default)]
    pub current_expression: Option<String>,
    #[serde(default)]
    pub reset_combo: bool,
    pub action: ActionNode,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct ComboSpec {
    #[serde(default = "default_poke_signal")]
    pub trigger_signal: String,
    #[serde(default = "default_combo_window")]
    pub window_ms: u64,
    #[serde(default = "default_true")]
    pub loop_steps: bool,
    #[serde(default, alias = "loop")]
    pub loop_flag: Option<bool>,
    #[serde(default)]
    pub steps: Vec<ActionNode>,
    #[serde(default)]
    pub override_when: Vec<ComboOverrideSpec>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct HoldGestureSpec {
    #[serde(default = "default_hold_signal")]
    pub signal: String,
    #[serde(default = "default_hold_threshold")]
    pub threshold_ms: u64,
    pub hold_action: ActionNode,
    #[serde(default)]
    pub release_action: Option<ActionNode>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct ShakeGestureSpec {
    #[serde(default = "default_shake_window")]
    pub window_ms: u64,
    #[serde(default = "default_shake_speed")]
    pub min_speed_px_s: f32,
    #[serde(default = "default_shake_reversals")]
    pub reversals: u8,
    pub action: ActionNode,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct PoolVariantSpec {
    pub variant_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_weight")]
    pub weight: u32,
    #[serde(default)]
    pub daily_limit: Option<u32>,
    #[serde(default)]
    pub cooldown_ms: Option<u64>,
    #[serde(default)]
    pub when: Option<ConditionSpec>,
    #[serde(default)]
    pub phases: Vec<ActionNode>,
    #[serde(default)]
    pub dwell_pool: Vec<ActionNode>,
    #[serde(default)]
    pub leave_phase: Option<ActionNode>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct TimelineSpecFile {
    pub schema_version: u32,
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub trigger_domain: String,
    pub form: String,
    pub priority: String,
    #[serde(default)]
    pub allowed_styles: Vec<String>,
    #[serde(default)]
    pub auto_random: bool,
    #[serde(default)]
    pub cooldown_ms: u64,
    #[serde(default)]
    pub cooldown_exempt: bool,
    #[serde(default)]
    pub suppress_domains: Vec<String>,
    #[serde(default)]
    pub default_facing: Option<String>,
    #[serde(default = "default_true")]
    pub enabled_by_default: bool,

    // state_takeover
    #[serde(default)]
    pub debounce_ms: u64,
    #[serde(default)]
    pub habituate_after_ms: Option<u64>,
    #[serde(default)]
    pub condition: Option<ConditionSpec>,
    #[serde(default)]
    pub enter: Option<ActionNode>,
    #[serde(default)]
    pub hold: Option<ActionNode>,
    #[serde(default)]
    pub exit: Option<Value>,

    // event_pulse
    #[serde(default)]
    pub cases: Vec<PulseCaseSpec>,

    // multi_stage
    #[serde(default)]
    pub metric: Option<MetricSpec>,
    #[serde(default)]
    pub guard: Option<ConditionSpec>,
    #[serde(default)]
    pub stages: Vec<MultiStageItem>,
    #[serde(default)]
    pub repeat_after: Option<RepeatAfterSpec>,

    // combo_gesture
    #[serde(default)]
    pub combo: Option<ComboSpec>,
    #[serde(default)]
    pub hold_gesture: Option<HoldGestureSpec>,
    #[serde(default)]
    pub shake_gesture: Option<ShakeGestureSpec>,

    // scheduled_pool
    #[serde(default = "default_true")]
    pub avoid_repeat: bool,
    #[serde(default)]
    pub trigger_mode: Option<String>,
    #[serde(default)]
    pub interval_ms: Option<u64>,
    #[serde(default)]
    pub interval_ms_by_style: HashMap<String, u64>,
    #[serde(default)]
    pub dwell_start_ms: Option<u64>,
    #[serde(default)]
    pub dwell_swap_interval_ms: Option<u64>,
    #[serde(default)]
    pub variants: Vec<PoolVariantSpec>,
}

fn default_true() -> bool {
    true
}
fn default_weight() -> u32 {
    10
}
fn default_poke_signal() -> String {
    "poke_triggered".to_owned()
}
fn default_combo_window() -> u64 {
    650
}
fn default_hold_signal() -> String {
    "pointer_held_on_robot_ms".to_owned()
}
fn default_hold_threshold() -> u64 {
    450
}
fn default_shake_window() -> u64 {
    4000
}
fn default_shake_speed() -> f32 {
    450.0
}
fn default_shake_reversals() -> u8 {
    3
}

/// 通用声明式 `.timeline.json` 运行时控制器。
pub(crate) struct DeclarativeTimeline {
    id_static: &'static str,
    domain_static: &'static str,
    spec: TimelineSpecFile,
    default_facing: FacingPolicy,
    // 通用状态
    rng_state: u64,
    cooldown_remaining_ms: u64,
    prev_signals: HashMap<String, String>,
    // state_takeover
    cond_elapsed_ms: u64,
    active: bool,
    habituated: bool,
    active_elapsed_ms: u64,
    enter_remaining_ms: u64,
    exit_remaining_ms: u64,
    // multi_stage
    fired_stages: Vec<bool>,
    max_metric_reached: f64,
    last_repeat_bucket: Option<u64>,
    // combo_gesture
    combo_step: usize,
    combo_timer_ms: u64,
    hold_active: bool,
    shake_last_x: Option<f32>,
    shake_last_dir: i8,
    shake_reversals: u8,
    shake_window_ms: u64,
    // scheduled_pool
    pool_elapsed_ms: u64,
    active_variant: Option<usize>,
    variant_elapsed_ms: u64,
    last_variant_id: Option<String>,
    last_day_weekday: u8,
    daily_counts: HashMap<String, u32>,
    variant_cooldowns: HashMap<String, u64>,
    prev_guard: bool,
    leave_cache: Option<ActionNode>,
}

impl DeclarativeTimeline {
    pub(crate) fn from_embedded(
        id_static: &'static str,
        domain_static: &'static str,
        json_str: &str,
    ) -> Self {
        let spec: TimelineSpecFile = serde_json::from_str(json_str)
            .expect("embedded declarative timeline JSON must be valid");
        let default_facing = spec
            .default_facing
            .as_deref()
            .map(parse_facing)
            .unwrap_or_default();
        let stage_len = spec.stages.len();
        Self {
            id_static,
            domain_static,
            spec,
            default_facing,
            rng_state: 0x9E37_79B9_7F4A_7C15,
            cooldown_remaining_ms: 0,
            prev_signals: HashMap::new(),
            cond_elapsed_ms: 0,
            active: false,
            habituated: false,
            active_elapsed_ms: 0,
            enter_remaining_ms: 0,
            exit_remaining_ms: 0,
            fired_stages: vec![false; stage_len],
            max_metric_reached: 0.0,
            last_repeat_bucket: None,
            combo_step: 0,
            combo_timer_ms: 0,
            hold_active: false,
            shake_last_x: None,
            shake_last_dir: 0,
            shake_reversals: 0,
            shake_window_ms: 0,
            pool_elapsed_ms: 0,
            active_variant: None,
            variant_elapsed_ms: 0,
            last_variant_id: None,
            last_day_weekday: 0,
            daily_counts: HashMap::new(),
            variant_cooldowns: HashMap::new(),
            prev_guard: false,
            leave_cache: None,
        }
    }

    fn next_rand(&mut self) -> u64 {
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng_state = x;
        x
    }

    fn style_allowed(&self, style: RobotCompanionStyle, override_list: &[String]) -> bool {
        let list = if !override_list.is_empty() {
            override_list
        } else if !self.spec.allowed_styles.is_empty() {
            &self.spec.allowed_styles
        } else {
            return style != RobotCompanionStyle::Quiet;
        };
        let key = match style {
            RobotCompanionStyle::Playful => "playful",
            RobotCompanionStyle::Balanced => "balanced",
            RobotCompanionStyle::Quiet => "quiet",
        };
        list.iter().any(|s| s.eq_ignore_ascii_case(key))
    }

    fn build_directive(
        &mut self,
        node: &ActionNode,
        priority_override: Option<&str>,
    ) -> TimelineDirective {
        let bubble = if node.bubbles.is_empty() {
            None
        } else {
            let idx = (self.next_rand() as usize) % node.bubbles.len();
            Some(Cow::Owned(node.bubbles[idx].clone()))
        };
        let prio_str = node
            .priority
            .as_deref()
            .or(priority_override)
            .unwrap_or(&self.spec.priority);
        let facing = node
            .facing
            .as_deref()
            .map(parse_facing)
            .unwrap_or(self.default_facing);
        let mut dir = TimelineDirective::from_stage(&node.expression, prio_str, node.duration_ms)
            .with_gesture_str(node.gesture.as_deref())
            .with_fx_str(node.fx.as_deref())
            .with_facing(facing);
        if let Some(b) = bubble {
            dir = dir.with_bubble(b);
        }
        dir
    }

    fn eval_condition(&self, cond: &ConditionSpec, ctx: &TimelineContext) -> bool {
        match cond {
            ConditionSpec::All { all } => all.iter().all(|c| self.eval_condition(c, ctx)),
            ConditionSpec::Any { any } => any.iter().any(|c| self.eval_condition(c, ctx)),
            ConditionSpec::Not { not } => !self.eval_condition(not, ctx),
            ConditionSpec::Leaf(leaf) => self.eval_leaf(leaf, ctx),
        }
    }

    fn eval_leaf(&self, leaf: &LeafCondition, ctx: &TimelineContext) -> bool {
        let op = leaf.op.trim().to_ascii_lowercase();
        let sig_val = read_signal(&leaf.signal, ctx);
        match op.as_str() {
            "is_some" => !sig_val.is_none(),
            "is_none" => sig_val.is_none(),
            "changed" => {
                let cur = sig_val.to_key();
                self.prev_signals
                    .get(&leaf.signal)
                    .is_some_and(|prev| prev != &cur)
            }
            "==" => leaf.value.as_ref().is_some_and(|v| sig_val.eq_json(v)),
            "!=" => leaf.value.as_ref().is_some_and(|v| !sig_val.eq_json(v)),
            ">" | ">=" | "<" | "<=" => {
                let Some(lhs) = sig_val.as_f64() else {
                    return false;
                };
                let Some(rhs) = leaf.value.as_ref().and_then(Value::as_f64) else {
                    return false;
                };
                match op.as_str() {
                    ">" => lhs > rhs,
                    ">=" => lhs >= rhs,
                    "<" => lhs < rhs,
                    "<=" => lhs <= rhs,
                    _ => false,
                }
            }
            "between" => {
                let Some(lhs) = sig_val.as_f64() else {
                    return false;
                };
                let Some(arr) = leaf.value.as_ref().and_then(Value::as_array) else {
                    return false;
                };
                if arr.len() != 2 {
                    return false;
                }
                let (Some(min), Some(max)) = (arr[0].as_f64(), arr[1].as_f64()) else {
                    return false;
                };
                if min <= max {
                    lhs >= min && lhs <= max
                } else {
                    lhs >= min || lhs <= max
                }
            }
            "in" => {
                let Some(arr) = leaf.value.as_ref().and_then(Value::as_array) else {
                    return false;
                };
                arr.iter().any(|v| sig_val.eq_json(v))
            }
            _ => false,
        }
    }

    fn tick_state_takeover(
        &mut self,
        dt_ms: u64,
        ctx: &TimelineContext,
    ) -> Option<TimelineDirective> {
        let matched = self
            .spec
            .condition
            .as_ref()
            .is_some_and(|c| self.eval_condition(c, ctx));

        if matched {
            self.exit_remaining_ms = 0;
            self.cond_elapsed_ms = self.cond_elapsed_ms.saturating_add(dt_ms);
            if !self.active && self.cond_elapsed_ms >= self.spec.debounce_ms {
                self.active = true;
                self.habituated = false;
                self.active_elapsed_ms = 0;
                self.enter_remaining_ms = self
                    .spec
                    .enter
                    .as_ref()
                    .and_then(|e| e.duration_ms)
                    .unwrap_or(0);
            }
            if !self.active {
                return None;
            }
            self.active_elapsed_ms = self.active_elapsed_ms.saturating_add(dt_ms);

            if let Some(hab_ms) = self.spec.habituate_after_ms
                && self.active_elapsed_ms >= hab_ms
            {
                if !self.habituated {
                    self.habituated = true;
                    if let Some(exit_node) = self.parse_action_exit() {
                        self.exit_remaining_ms = exit_node.duration_ms.unwrap_or(1000);
                    }
                }
                if self.exit_remaining_ms > 0 {
                    self.exit_remaining_ms = self.exit_remaining_ms.saturating_sub(dt_ms);
                    return self
                        .parse_action_exit()
                        .map(|n| self.build_directive(&n, None));
                }
                return None;
            }

            if self.enter_remaining_ms > 0 {
                self.enter_remaining_ms = self.enter_remaining_ms.saturating_sub(dt_ms);
                if let Some(enter) = self.spec.enter.clone() {
                    return Some(self.build_directive(&enter, None));
                }
            }
            return self
                .spec
                .hold
                .clone()
                .map(|hold| self.build_directive(&hold, None));
        }

        // condition == false
        self.cond_elapsed_ms = 0;
        if self.active {
            self.active = false;
            self.active_elapsed_ms = 0;
            self.enter_remaining_ms = 0;
            if !self.habituated
                && let Some(exit_node) = self.parse_action_exit()
            {
                self.exit_remaining_ms = exit_node.duration_ms.unwrap_or(1200);
            }
            self.habituated = false;
        }
        if self.exit_remaining_ms > 0 {
            self.exit_remaining_ms = self.exit_remaining_ms.saturating_sub(dt_ms);
            return self
                .parse_action_exit()
                .map(|n| self.build_directive(&n, None));
        }
        None
    }

    fn parse_action_exit(&self) -> Option<ActionNode> {
        self.spec
            .exit
            .as_ref()
            .and_then(|v| serde_json::from_value::<ActionNode>(v.clone()).ok())
    }

    fn parse_multi_stage_exit(&self) -> Option<MultiStageExit> {
        self.spec
            .exit
            .as_ref()
            .and_then(|v| serde_json::from_value::<MultiStageExit>(v.clone()).ok())
    }

    fn tick_event_pulse(
        &mut self,
        _dt_ms: u64,
        ctx: &TimelineContext,
    ) -> Option<TimelineDirective> {
        if self.cooldown_remaining_ms > 0 {
            return None;
        }
        let cases = self.spec.cases.clone();
        for case in &cases {
            if self.eval_condition(&case.when, ctx) {
                if case.action.duration_ms.is_none() {
                    continue;
                }
                let cd = case.cooldown_ms.unwrap_or(self.spec.cooldown_ms);
                self.cooldown_remaining_ms = cd;
                return Some(self.build_directive(&case.action, case.priority.as_deref()));
            }
        }
        None
    }

    fn tick_multi_stage(
        &mut self,
        _dt_ms: u64,
        ctx: &TimelineContext,
    ) -> Option<TimelineDirective> {
        let guard_ok = self
            .spec
            .guard
            .as_ref()
            .is_none_or(|g| self.eval_condition(g, ctx));
        let metric_val = self
            .spec
            .metric
            .as_ref()
            .and_then(|m| read_signal(&m.signal, ctx).as_f64())
            .unwrap_or(0.0);

        if !guard_ok || metric_val < self.max_metric_reached {
            let reached = self.max_metric_reached;
            self.max_metric_reached = 0.0;
            self.fired_stages.fill(false);
            self.last_repeat_bucket = None;
            if let Some(exit) = self.parse_multi_stage_exit()
                && reached >= exit.min_reached_at
            {
                return Some(self.build_directive(&exit.action, None));
            }
            return None;
        }

        if metric_val > self.max_metric_reached {
            self.max_metric_reached = metric_val;
        }

        let stages = self.spec.stages.clone();
        let mut persistent_mood: Option<ActionNode> = None;
        for (idx, stage) in stages.iter().enumerate() {
            if metric_val >= stage.at {
                if stage.once {
                    if !self.fired_stages[idx] {
                        self.fired_stages[idx] = true;
                        return Some(self.build_directive(&stage.action, None));
                    }
                } else {
                    persistent_mood = Some(stage.action.clone());
                }
            }
        }

        if let Some(rep) = self.spec.repeat_after.clone()
            && !rep.actions.is_empty()
            && rep.interval > 0.0
            && metric_val >= rep.start_at
        {
            let bucket = ((metric_val - rep.start_at) / rep.interval).floor() as u64;
            if self.last_repeat_bucket != Some(bucket) {
                self.last_repeat_bucket = Some(bucket);
                let action = &rep.actions[(bucket as usize) % rep.actions.len()];
                return Some(self.build_directive(action, None));
            }
        }

        persistent_mood.map(|a| self.build_directive(&a, None))
    }

    fn tick_combo_gesture(
        &mut self,
        dt_ms: u64,
        ctx: &TimelineContext,
    ) -> Option<TimelineDirective> {
        if self.combo_timer_ms > 0 {
            self.combo_timer_ms = self.combo_timer_ms.saturating_sub(dt_ms);
            if self.combo_timer_ms == 0 {
                self.combo_step = 0;
            }
        }

        // 1. 长按手势
        if let Some(hold) = self.spec.hold_gesture.clone() {
            let held_ms = read_signal(&hold.signal, ctx).as_f64().unwrap_or(0.0) as u64;
            if held_ms >= hold.threshold_ms {
                self.hold_active = true;
                return Some(self.build_directive(&hold.hold_action, None));
            } else if self.hold_active {
                self.hold_active = false;
                if let Some(release) = hold.release_action {
                    return Some(self.build_directive(&release, None));
                }
            }
        }

        // 2. 连击手势
        if let Some(combo) = self.spec.combo.clone() {
            let triggered = read_signal(&combo.trigger_signal, ctx)
                .as_bool()
                .unwrap_or(false);
            if triggered && !combo.steps.is_empty() {
                for ov in &combo.override_when {
                    if !self.style_allowed(ctx.companion_style, &ov.allowed_styles) {
                        continue;
                    }
                    let expr_match = ov.current_expression.as_deref().is_none_or(|expected| {
                        ctx.current_expression
                            .is_some_and(|cur| expression_to_snake(cur).eq_ignore_ascii_case(expected))
                    });
                    if expr_match {
                        if ov.reset_combo {
                            self.combo_step = 0;
                            self.combo_timer_ms = 0;
                        }
                        return Some(self.build_directive(&ov.action, None));
                    }
                }
                let loop_steps = combo.loop_flag.unwrap_or(combo.loop_steps);
                let idx = if loop_steps {
                    self.combo_step % combo.steps.len()
                } else {
                    self.combo_step.min(combo.steps.len() - 1)
                };
                self.combo_step = self.combo_step.saturating_add(1);
                self.combo_timer_ms = combo.window_ms;
                return Some(self.build_directive(&combo.steps[idx], None));
            }
        }

        // 3. 鼠标快速左右逗弄
        if let Some(shake) = self.spec.shake_gesture.clone() {
            if self.shake_window_ms > 0 {
                self.shake_window_ms = self.shake_window_ms.saturating_sub(dt_ms);
                if self.shake_window_ms == 0 {
                    self.shake_reversals = 0;
                    self.shake_last_dir = 0;
                }
            }
            if let Some((cx, _)) = ctx.cursor_rel
                && ctx.cursor_speed_px_s >= shake.min_speed_px_s
            {
                if let Some(prev_x) = self.shake_last_x {
                    let dx = cx - prev_x;
                    if dx.abs() >= 0.08 {
                        let dir = if dx > 0.0 { 1 } else { -1 };
                        if self.shake_last_dir != 0 && self.shake_last_dir != dir {
                            self.shake_reversals = self.shake_reversals.saturating_add(1);
                            self.shake_window_ms = shake.window_ms;
                        }
                        self.shake_last_dir = dir;
                    }
                }
                self.shake_last_x = Some(cx);
                if self.shake_reversals >= shake.reversals {
                    self.shake_reversals = 0;
                    self.shake_window_ms = 0;
                    return Some(self.build_directive(&shake.action, None));
                }
            } else {
                self.shake_last_x = None;
            }
        }

        None
    }

    fn tick_scheduled_pool(
        &mut self,
        dt_ms: u64,
        ctx: &TimelineContext,
    ) -> Option<TimelineDirective> {
        // 跨零点重置单日次数计数
        if self.last_day_weekday != ctx.weekday {
            self.last_day_weekday = ctx.weekday;
            self.daily_counts.clear();
        }
        for rem in self.variant_cooldowns.values_mut() {
            *rem = rem.saturating_sub(dt_ms);
        }

        let guard_ok = self
            .spec
            .guard
            .as_ref()
            .or(self.spec.condition.as_ref())
            .is_none_or(|g| self.eval_condition(g, ctx));

        let on_enter_mode = self
            .spec
            .trigger_mode
            .as_deref()
            .is_some_and(|m| m.eq_ignore_ascii_case("on_enter"));

        if on_enter_mode {
            if self.prev_guard && !guard_ok {
                if let Some(idx) = self.active_variant
                    && let Some(leave) = self.spec.variants[idx].leave_phase.clone()
                {
                    self.exit_remaining_ms = leave.duration_ms.unwrap_or(900);
                    self.leave_cache = Some(leave);
                }
                self.active_variant = None;
                self.variant_elapsed_ms = 0;
            }
            self.prev_guard = guard_ok;

            if !guard_ok {
                if self.exit_remaining_ms > 0 {
                    self.exit_remaining_ms = self.exit_remaining_ms.saturating_sub(dt_ms);
                    return self
                        .leave_cache
                        .clone()
                        .map(|n| self.build_directive(&n, None));
                }
                self.leave_cache = None;
                return None;
            }

            if self.active_variant.is_none() {
                self.active_variant = self.pick_pool_variant(ctx);
                self.variant_elapsed_ms = 0;
            }
            return self.advance_active_variant(dt_ms, true);
        }

        // interval 模式
        if !guard_ok {
            self.pool_elapsed_ms = 0;
            self.active_variant = None;
            self.variant_elapsed_ms = 0;
            return None;
        }

        if self.active_variant.is_some() {
            return self.advance_active_variant(dt_ms, false);
        }

        let interval = self.style_interval_ms(ctx.companion_style);
        self.pool_elapsed_ms = self.pool_elapsed_ms.saturating_add(dt_ms);
        if self.cooldown_remaining_ms == 0 && self.pool_elapsed_ms >= interval {
            self.pool_elapsed_ms = 0;
            self.active_variant = self.pick_pool_variant(ctx);
            self.variant_elapsed_ms = 0;
            self.cooldown_remaining_ms = self.spec.cooldown_ms;
            return self.advance_active_variant(0, false);
        }
        None
    }

    fn style_interval_ms(&self, style: RobotCompanionStyle) -> u64 {
        let key = match style {
            RobotCompanionStyle::Playful => "playful",
            RobotCompanionStyle::Balanced => "balanced",
            RobotCompanionStyle::Quiet => "quiet",
        };
        self.spec
            .interval_ms_by_style
            .get(key)
            .copied()
            .or(self.spec.interval_ms)
            .unwrap_or(18_000)
    }

    fn pick_pool_variant(&mut self, ctx: &TimelineContext) -> Option<usize> {
        let mut eligible = Vec::new();
        for (i, v) in self.spec.variants.iter().enumerate() {
            if let Some(cond) = &v.when
                && !self.eval_condition(cond, ctx)
            {
                continue;
            }
            if let Some(limit) = v.daily_limit
                && self.daily_counts.get(&v.variant_id).copied().unwrap_or(0) >= limit
            {
                continue;
            }
            if self
                .variant_cooldowns
                .get(&v.variant_id)
                .copied()
                .unwrap_or(0)
                > 0
            {
                continue;
            }
            eligible.push(i);
        }
        if eligible.is_empty() {
            return None;
        }
        let filtered: Vec<usize> = if self.spec.avoid_repeat && eligible.len() > 1 {
            eligible
                .iter()
                .copied()
                .filter(|&i| {
                    self.last_variant_id.as_deref() != Some(self.spec.variants[i].variant_id.as_str())
                })
                .collect()
        } else {
            eligible
        };
        let total_w: u32 = filtered
            .iter()
            .map(|&i| self.spec.variants[i].weight.max(1))
            .sum();
        let mut roll = (self.next_rand() as u32) % total_w.max(1);
        let mut chosen = filtered[0];
        for &idx in &filtered {
            let w = self.spec.variants[idx].weight.max(1);
            if roll < w {
                chosen = idx;
                break;
            }
            roll -= w;
        }
        let vid = self.spec.variants[chosen].variant_id.clone();
        self.last_variant_id = Some(vid.clone());
        *self.daily_counts.entry(vid.clone()).or_insert(0) += 1;
        if let Some(cd) = self.spec.variants[chosen].cooldown_ms {
            self.variant_cooldowns.insert(vid, cd);
        }
        Some(chosen)
    }

    fn advance_active_variant(
        &mut self,
        dt_ms: u64,
        hold_last: bool,
    ) -> Option<TimelineDirective> {
        let idx = self.active_variant?;
        self.variant_elapsed_ms = self.variant_elapsed_ms.saturating_add(dt_ms);
        let variant = self.spec.variants.get(idx)?.clone();

        if let Some(dwell_start) = self.spec.dwell_start_ms
            && self.variant_elapsed_ms >= dwell_start
            && !variant.dwell_pool.is_empty()
        {
            let swap = self.spec.dwell_swap_interval_ms.unwrap_or(3200).max(500);
            let slot = ((self.variant_elapsed_ms - dwell_start) / swap) as usize;
            let node = &variant.dwell_pool[slot % variant.dwell_pool.len()];
            return Some(self.build_directive(node, None));
        }

        let mut acc = 0u64;
        for phase in &variant.phases {
            let dur = phase.duration_ms.unwrap_or(u64::MAX);
            acc = acc.saturating_add(dur);
            if self.variant_elapsed_ms < acc {
                return Some(self.build_directive(phase, None));
            }
        }
        if hold_last {
            return variant
                .phases
                .last()
                .map(|p| self.build_directive(p, None));
        }
        self.active_variant = None;
        self.variant_elapsed_ms = 0;
        None
    }
}

impl IslandTimeline for DeclarativeTimeline {
    fn id(&self) -> &'static str {
        self.id_static
    }

    fn trigger_domain(&self) -> &'static str {
        self.domain_static
    }

    fn auto_random(&self) -> bool {
        self.spec.auto_random
    }

    fn suppress_domains_dyn(&self) -> &[String] {
        &self.spec.suppress_domains
    }

    fn tick(&mut self, dt_ms: u64, ctx: &TimelineContext) -> Option<TimelineDirective> {
        if !self.spec.enabled_by_default {
            return None;
        }
        self.rng_state = self.rng_state.wrapping_add(dt_ms.wrapping_mul(31));
        self.cooldown_remaining_ms = self.cooldown_remaining_ms.saturating_sub(dt_ms);

        let allow_style = self.style_allowed(ctx.companion_style, &[]);
        let is_high = parse_priority(&self.spec.priority) >= lumi_island::ReactionPriority::Interactive;
        if !allow_style && !is_high {
            return None;
        }

        let result = match self.spec.form.trim().to_ascii_lowercase().as_str() {
            "state_takeover" => self.tick_state_takeover(dt_ms, ctx),
            "event_pulse" => self.tick_event_pulse(dt_ms, ctx),
            "multi_stage" => self.tick_multi_stage(dt_ms, ctx),
            "combo_gesture" => self.tick_combo_gesture(dt_ms, ctx),
            "scheduled_pool" => self.tick_scheduled_pool(dt_ms, ctx),
            _ => None,
        };

        // 刷新 changed 运算所需的信号快照（轻量记录常用标量）
        self.prev_signals.insert(
            "network_online".to_owned(),
            ctx.network_online.to_string(),
        );
        self.prev_signals.insert(
            "avoidance_side".to_owned(),
            ctx.avoidance_side.as_str().to_owned(),
        );
        result
    }
}

enum SignalValue {
    None,
    Bool(bool),
    Num(f64),
    Str(&'static str),
}

impl SignalValue {
    fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }

    fn as_f64(&self) -> Option<f64> {
        match *self {
            Self::Num(n) => Some(n),
            _ => None,
        }
    }

    fn as_bool(&self) -> Option<bool> {
        match *self {
            Self::Bool(b) => Some(b),
            _ => None,
        }
    }

    fn eq_json(&self, v: &Value) -> bool {
        match (self, v) {
            (Self::Bool(b), Value::Bool(vb)) => b == vb,
            (Self::Num(n), Value::Number(vn)) => vn.as_f64().is_some_and(|x| (*n - x).abs() < 1e-6),
            (Self::Str(s), Value::String(vs)) => s.eq_ignore_ascii_case(vs),
            (Self::None, Value::Null) => true,
            _ => false,
        }
    }

    fn to_key(&self) -> String {
        match *self {
            Self::None => "null".to_owned(),
            Self::Bool(b) => b.to_string(),
            Self::Num(n) => format!("{n:.2}"),
            Self::Str(s) => s.to_owned(),
        }
    }
}

fn read_signal(name: &str, ctx: &TimelineContext) -> SignalValue {
    match name.trim() {
        "companion_style" => SignalValue::Str(match ctx.companion_style {
            RobotCompanionStyle::Playful => "playful",
            RobotCompanionStyle::Balanced => "balanced",
            RobotCompanionStyle::Quiet => "quiet",
        }),
        "video_playing" => SignalValue::Bool(ctx.video_playing),
        "music_playing" => SignalValue::Bool(ctx.music_playing),
        "in_work_hours" => SignalValue::Bool(ctx.in_work_hours),
        "avoidance_near" => SignalValue::Bool(ctx.avoidance_near),
        "avoidance_shifted" => SignalValue::Bool(ctx.avoidance_shifted),
        "avoidance_covered" => SignalValue::Bool(ctx.avoidance_covered),
        "foreground_fullscreen" => SignalValue::Bool(ctx.foreground_fullscreen),
        "foreground_maximized" => SignalValue::Bool(ctx.foreground_maximized),
        "camera_on" => SignalValue::Bool(ctx.camera_on),
        "mic_on" => SignalValue::Bool(ctx.mic_on),
        "dnd_enabled" => SignalValue::Bool(ctx.dnd_enabled),
        "avoidance_side" => SignalValue::Str(ctx.avoidance_side.as_str()),
        "local_minute" => SignalValue::Num(f64::from(ctx.local_minute)),
        "weekday" => SignalValue::Num(f64::from(ctx.weekday)),
        "idle_secs" => SignalValue::Num(f64::from(ctx.idle_secs)),
        "active_streak_secs" => SignalValue::Num(f64::from(ctx.active_streak_secs)),
        "typing_streak_secs" => SignalValue::Num(f64::from(ctx.typing_streak_secs)),
        "cursor_speed_px_s" => SignalValue::Num(f64::from(ctx.cursor_speed_px_s)),
        "pointer_held_on_robot_ms" => SignalValue::Num(f64::from(ctx.pointer_held_on_robot_ms)),
        "poke_triggered" => SignalValue::Bool(ctx.poke_triggered),
        "drag_hovering" => SignalValue::Bool(ctx.drag_hovering),
        "audio_energy" => SignalValue::Num(f64::from(ctx.audio_energy)),
        "weather_expression" => ctx
            .weather_expression
            .map_or(SignalValue::None, |e| SignalValue::Str(expression_to_snake(e))),
        "network_online" => SignalValue::Bool(ctx.network_online),
        "cpu_load_pct" => SignalValue::Num(f64::from(ctx.cpu_load_pct)),
        "notify_channel" => ctx
            .notify_channel
            .map_or(SignalValue::None, |c| SignalValue::Str(c.as_str())),
        "notify_burst_5s" => SignalValue::Num(f64::from(ctx.notify_burst_5s)),
        "clipboard_event" => ctx
            .clipboard_event
            .map_or(SignalValue::None, |c| SignalValue::Str(c.as_str())),
        "clipboard_text_burst_4s" => SignalValue::Num(f64::from(ctx.clipboard_text_burst_4s)),
        "volume_edge" => ctx
            .volume_edge
            .map_or(SignalValue::None, |v| SignalValue::Str(v.as_str())),
        "last_fullscreen_secs" => ctx
            .last_fullscreen_secs
            .map_or(SignalValue::None, |s| SignalValue::Num(f64::from(s))),
        _ => SignalValue::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_core::expressions::Expression;

    #[test]
    fn state_takeover_debounce_enter_hold_exit_works() {
        let json = r#"{
          "schema_version": 1,
          "id": "network_state",
          "trigger_domain": "network",
          "form": "state_takeover",
          "priority": "alert",
          "allowed_styles": ["playful", "balanced", "quiet"],
          "debounce_ms": 1000,
          "condition": { "signal": "network_online", "op": "==", "value": false },
          "enter": { "expression": "shocked", "duration_ms": 500, "bubbles": ["断网了!"] },
          "hold": { "expression": "offline", "duration_ms": null },
          "exit": { "expression": "happy", "duration_ms": 1000, "bubbles": ["满血复活"] }
        }"#;
        let mut tl = DeclarativeTimeline::from_embedded("network_state", "network", json);
        let mut ctx = TimelineContext {
            network_online: false,
            ..TimelineContext::default()
        };
        assert!(tl.tick(500, &ctx).is_none());
        let enter = tl.tick(500, &ctx).expect("enters after debounce");
        assert_eq!(enter.expression, Expression::Shocked);
        assert_eq!(enter.bubble.as_deref(), Some("断网了!"));
        let hold = tl.tick(500, &ctx).expect("transitions to hold");
        assert_eq!(hold.expression, Expression::Offline);
        assert!(hold.duration_secs.is_none());

        ctx.network_online = true;
        let exit = tl.tick(500, &ctx).expect("exits on recovery");
        assert_eq!(exit.expression, Expression::Happy);
        assert_eq!(exit.bubble.as_deref(), Some("满血复活"));
    }

    #[test]
    fn event_pulse_matches_first_case_and_respects_cooldown() {
        let json = r#"{
          "schema_version": 1,
          "id": "notify_reaction",
          "trigger_domain": "notify",
          "form": "event_pulse",
          "priority": "event",
          "cooldown_ms": 2000,
          "cases": [
            {
              "name": "flood",
              "priority": "interactive",
              "when": { "all": [
                { "signal": "notify_channel", "op": "is_some" },
                { "signal": "notify_burst_5s", "op": ">=", "value": 4 }
              ]},
              "action": { "expression": "overloaded", "duration_ms": 2000 }
            },
            {
              "name": "work",
              "when": { "signal": "notify_channel", "op": "==", "value": "work" },
              "action": { "expression": "boss", "duration_ms": 1500 }
            }
          ]
        }"#;
        let mut tl = DeclarativeTimeline::from_embedded("notify_reaction", "notify", json);
        let ctx = TimelineContext {
            notify_channel: Some(super::super::timeline_registry::NotifyChannel::Work),
            notify_burst_5s: 5,
            ..TimelineContext::default()
        };
        let d = tl.tick(500, &ctx).expect("matches flood first");
        assert_eq!(d.expression, Expression::Overloaded);
        assert_eq!(d.priority, lumi_island::ReactionPriority::Interactive);
        // 冷却期内不再触发
        assert!(tl.tick(500, &ctx).is_none());
    }
}
