use serde::Deserialize;

use super::timeline_registry::{
    AvoidanceSide, FacingPolicy, IslandTimeline, TimelineContext, TimelineDirective,
};

/// 内置默认配置（导入脚本更新时会自动原地替换此内联常量）
pub const DEFAULT_JSON: &str = r##"{
  "schema_version": 1,
  "id": "window_avoidance",
  "name": "前景与侧边窗口避让四剧本随机时间线",
  "trigger_domain": "window_avoidance",
  "form": "scheduled_pool",
  "priority": "event",
  "allowed_styles": [
    "playful",
    "balanced"
  ],
  "auto_random": false,
  "avoid_repeat": true,
  "trigger_mode": "on_enter",
  "dwell_start_ms": 5000,
  "dwell_swap_interval_ms": 3200,
  "habituate_after_ms": 14000,
  "default_facing": "toward_obstacle",
  "condition": {
    "any": [
      {
        "signal": "avoidance_near",
        "op": "==",
        "value": true
      },
      {
        "signal": "avoidance_shifted",
        "op": "==",
        "value": true
      },
      {
        "signal": "avoidance_covered",
        "op": "==",
        "value": true
      },
      {
        "signal": "avoidance_side",
        "op": "!=",
        "value": "none"
      }
    ]
  },
  "variants": [
    {
      "variant_id": "shy",
      "name": "社恐小可爱",
      "weight": 10,
      "phases": [
        {
          "expression": "wary",
          "gesture": "none",
          "fx": "question",
          "facing": "toward_obstacle",
          "priority": "event",
          "duration_ms": 600
        },
        {
          "expression": "shy",
          "gesture": "cover",
          "fx": "sweat",
          "facing": "away_from_obstacle",
          "priority": "event",
          "duration_ms": 1600
        },
        {
          "expression": "peek",
          "gesture": "none",
          "fx": "none",
          "facing": "toward_obstacle",
          "priority": "event",
          "duration_ms": 2800
        }
      ],
      "dwell_pool": [
        {
          "expression": "shy",
          "gesture": "cover",
          "fx": "sweat",
          "facing": "away_from_obstacle",
          "priority": "ambient",
          "duration_ms": 3200
        },
        {
          "expression": "yielding",
          "gesture": "none",
          "fx": "sweat",
          "facing": "away_from_obstacle",
          "priority": "ambient",
          "duration_ms": 3200
        },
        {
          "expression": "low_alert",
          "gesture": "wipe",
          "fx": "sweat",
          "facing": "away_from_obstacle",
          "priority": "ambient",
          "duration_ms": 3200
        }
      ],
      "leave_phase": {
        "expression": "relieved",
        "gesture": "wipe",
        "fx": "sigh",
        "facing": "none",
        "priority": "event",
        "duration_ms": 900
      }
    },
    {
      "variant_id": "curious",
      "name": "爱凑热闹",
      "weight": 10,
      "phases": [
        {
          "expression": "wink",
          "gesture": "wave",
          "fx": "sparkle",
          "facing": "toward_obstacle",
          "priority": "event",
          "duration_ms": 550
        },
        {
          "expression": "peek",
          "gesture": "none",
          "fx": "none",
          "facing": "toward_obstacle",
          "priority": "event",
          "duration_ms": 1850
        },
        {
          "expression": "thinking",
          "gesture": "chin_rest",
          "fx": "none",
          "facing": "toward_obstacle",
          "priority": "event",
          "duration_ms": 2600
        }
      ],
      "dwell_pool": [
        {
          "expression": "happy",
          "gesture": "thumbs_up",
          "fx": "sparkle",
          "facing": "toward_obstacle",
          "priority": "ambient",
          "duration_ms": 3200
        },
        {
          "expression": "confused",
          "gesture": "chin_rest",
          "fx": "question",
          "facing": "toward_obstacle",
          "priority": "ambient",
          "duration_ms": 3200
        },
        {
          "expression": "yawn",
          "gesture": "cover",
          "fx": "zzz",
          "facing": "toward_obstacle",
          "priority": "ambient",
          "duration_ms": 3200
        }
      ],
      "leave_phase": {
        "expression": "relieved",
        "gesture": "wipe",
        "fx": "sigh",
        "facing": "none",
        "priority": "event",
        "duration_ms": 900
      }
    },
    {
      "variant_id": "territorial",
      "name": "护地盘小凶",
      "weight": 10,
      "phases": [
        {
          "expression": "wary",
          "gesture": "none",
          "fx": "anger",
          "facing": "toward_obstacle",
          "priority": "event",
          "duration_ms": 450
        },
        {
          "expression": "pushing",
          "gesture": "push",
          "fx": "anger",
          "facing": "toward_obstacle",
          "priority": "event",
          "duration_ms": 1550
        },
        {
          "expression": "angry",
          "gesture": "shrug",
          "fx": "anger",
          "facing": "toward_obstacle",
          "priority": "event",
          "duration_ms": 3000
        }
      ],
      "dwell_pool": [
        {
          "expression": "annoyed",
          "gesture": "shrug",
          "fx": "anger",
          "facing": "toward_obstacle",
          "priority": "ambient",
          "duration_ms": 3200
        },
        {
          "expression": "pushing",
          "gesture": "push",
          "fx": "none",
          "facing": "toward_obstacle",
          "priority": "ambient",
          "duration_ms": 3200
        },
        {
          "expression": "sad",
          "gesture": "shrug",
          "fx": "sigh",
          "facing": "away_from_obstacle",
          "priority": "ambient",
          "duration_ms": 3200
        }
      ],
      "leave_phase": {
        "expression": "relieved",
        "gesture": "wipe",
        "fx": "sigh",
        "facing": "none",
        "priority": "event",
        "duration_ms": 900
      }
    },
    {
      "variant_id": "sandwiched",
      "name": "被挤扁彩蛋",
      "weight": 10,
      "phases": [
        {
          "expression": "shocked",
          "gesture": "raise",
          "fx": "question",
          "facing": "none",
          "priority": "event",
          "duration_ms": 500
        },
        {
          "expression": "squeezed",
          "gesture": "push",
          "fx": "sweat",
          "facing": "none",
          "priority": "event",
          "duration_ms": 1900
        },
        {
          "expression": "dizzy",
          "gesture": "push",
          "fx": "sweat",
          "facing": "none",
          "priority": "event",
          "duration_ms": 2600
        }
      ],
      "dwell_pool": [
        {
          "expression": "squeezed",
          "gesture": "cover",
          "fx": "sweat",
          "facing": "none",
          "priority": "ambient",
          "duration_ms": 3200
        },
        {
          "expression": "pushing",
          "gesture": "push",
          "fx": "anger",
          "facing": "none",
          "priority": "ambient",
          "duration_ms": 3200
        },
        {
          "expression": "sleepy",
          "gesture": "none",
          "fx": "sigh",
          "facing": "none",
          "priority": "ambient",
          "duration_ms": 3200
        }
      ],
      "leave_phase": {
        "expression": "relieved",
        "gesture": "wipe",
        "fx": "sigh",
        "facing": "none",
        "priority": "event",
        "duration_ms": 900
      }
    }
  ]
}"##;

#[derive(Debug, Clone, Deserialize)]
pub struct AvoidancePhase {
    pub expression: String,
    #[serde(default)]
    pub gesture: Option<String>,
    #[serde(default)]
    pub fx: Option<String>,
    #[serde(default)]
    pub facing: Option<String>,
    #[serde(default)]
    pub priority: Option<String>,
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AvoidanceVariant {
    pub variant_id: String,
    pub name: String,
    #[serde(default = "default_weight")]
    pub weight: u32,
    pub phases: Vec<AvoidancePhase>,
    #[serde(default)]
    pub dwell_pool: Vec<AvoidancePhase>,
    pub leave_phase: Option<AvoidancePhase>,
}

fn default_weight() -> u32 {
    10
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize)]
pub struct WindowAvoidanceConfig {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub trigger_domain: String,
    pub priority: String,
    #[serde(default = "default_true")]
    pub avoid_repeat: bool,
    #[serde(default = "default_dwell_start")]
    pub dwell_start_ms: u64,
    #[serde(default = "default_dwell_swap")]
    pub dwell_swap_interval_ms: u64,
    #[serde(default = "default_habituate")]
    pub habituate_after_ms: u64,
    #[serde(default)]
    pub default_facing: Option<String>,
    pub variants: Vec<AvoidanceVariant>,
}

fn default_dwell_start() -> u64 {
    5000
}

fn default_dwell_swap() -> u64 {
    3200
}

fn default_habituate() -> u64 {
    14000
}

impl WindowAvoidanceConfig {
    pub fn load_embedded() -> Self {
        serde_json::from_str(DEFAULT_JSON)
            .expect("embedded window_avoidance DEFAULT_JSON must be valid")
    }
}

fn parse_facing(raw: Option<&str>, fallback: Option<&str>) -> FacingPolicy {
    match raw.or(fallback).unwrap_or("none").to_ascii_lowercase().as_str() {
        "left" => FacingPolicy::Left,
        "right" => FacingPolicy::Right,
        "toward_obstacle" => FacingPolicy::TowardObstacle,
        "away_from_obstacle" => FacingPolicy::AwayFromObstacle,
        "toward_cursor" => FacingPolicy::TowardCursor,
        _ => FacingPolicy::None,
    }
}

pub struct WindowAvoidanceController {
    config: WindowAvoidanceConfig,
    was_active: bool,
    prev_side: AvoidanceSide,
    active_variant_idx: Option<usize>,
    last_variant_id: Option<String>,
    elapsed_ms: u64,
    habituated: bool,
    /// 记录上一 tick 发射的阶段签名，遵循边沿发射原则，避免 500ms 轮询重复触发瞬时 reaction
    last_stage_sig: Option<(usize, usize)>,
    rng_state: u64,
}

impl Default for WindowAvoidanceController {
    fn default() -> Self {
        Self {
            config: WindowAvoidanceConfig::load_embedded(),
            was_active: false,
            prev_side: AvoidanceSide::None,
            active_variant_idx: None,
            last_variant_id: None,
            elapsed_ms: 0,
            habituated: false,
            last_stage_sig: None,
            rng_state: 0x9E37_79B9_7F4A_7C15,
        }
    }
}

impl WindowAvoidanceController {
    fn next_rand(&mut self) -> u64 {
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng_state = x;
        x
    }

    fn pick_variant(&mut self) -> Option<usize> {
        let total = self.config.variants.len();
        if total == 0 {
            return None;
        }

        let candidates: Vec<usize> = if self.config.avoid_repeat && total > 1 {
            (0..total)
                .filter(|&i| {
                    self.last_variant_id.as_deref()
                        != Some(self.config.variants[i].variant_id.as_str())
                })
                .collect()
        } else {
            (0..total).collect()
        };

        let total_weight: u32 = candidates
            .iter()
            .map(|&i| self.config.variants[i].weight.max(1))
            .sum();

        let mut pick = (self.next_rand() as u32) % total_weight.max(1);
        for &idx in &candidates {
            let w = self.config.variants[idx].weight.max(1);
            if pick < w {
                self.last_variant_id = Some(self.config.variants[idx].variant_id.clone());
                return Some(idx);
            }
            pick -= w;
        }

        let fallback = candidates[0];
        self.last_variant_id = Some(self.config.variants[fallback].variant_id.clone());
        Some(fallback)
    }

    fn build_directive(&self, phase: &AvoidancePhase) -> TimelineDirective {
        let priority = phase
            .priority
            .as_deref()
            .unwrap_or(self.config.priority.as_str());
        let facing = parse_facing(
            phase.facing.as_deref(),
            self.config.default_facing.as_deref(),
        );

        TimelineDirective::from_stage(&phase.expression, priority, phase.duration_ms)
            .with_facing(facing)
    }

    fn is_avoiding(ctx: &TimelineContext) -> bool {
        ctx.avoidance_near
            || ctx.avoidance_shifted
            || ctx.avoidance_covered
            || ctx.avoidance_side != AvoidanceSide::None
    }
}

impl IslandTimeline for WindowAvoidanceController {
    fn id(&self) -> &'static str {
        "window_avoidance"
    }

    fn trigger_domain(&self) -> &'static str {
        "window_avoidance"
    }

    fn auto_random(&self) -> bool {
        false
    }

    fn tick(&mut self, dt_ms: u64, ctx: &TimelineContext) -> Option<TimelineDirective> {
        self.rng_state = self.rng_state.wrapping_add(dt_ms.wrapping_mul(31));
        let active = Self::is_avoiding(ctx);

        // 1. 检测离开边沿：避让 -> 空旷，发射一次 leave_phase 舒气收尾
        if self.was_active && !active {
            let leave_dir = self
                .active_variant_idx
                .and_then(|idx| self.config.variants.get(idx))
                .and_then(|v| v.leave_phase.as_ref())
                .map(|p| self.build_directive(p));

            self.was_active = false;
            self.prev_side = AvoidanceSide::None;
            self.active_variant_idx = None;
            self.elapsed_ms = 0;
            self.habituated = false;
            self.last_stage_sig = None;
            return leave_dir;
        }

        if !active {
            return None;
        }

        // 2. 检测进入边沿：随机抽选一套剧本并锁定；窗口换边时重置冷静计时
        if !self.was_active {
            self.active_variant_idx = self.pick_variant();
            self.elapsed_ms = 0;
            self.habituated = false;
            self.last_stage_sig = None;
            self.was_active = true;
        } else if self.prev_side != ctx.avoidance_side {
            self.elapsed_ms = 0;
            self.habituated = false;
            self.last_stage_sig = None;
        }
        self.prev_side = ctx.avoidance_side;
        self.elapsed_ms = self.elapsed_ms.saturating_add(dt_ms);

        // 3. 超时冷静恢复：持续避让超过 habituate_after_ms，仅在边沿发射一次舒气后静默
        if self.elapsed_ms >= self.config.habituate_after_ms {
            if !self.habituated {
                self.habituated = true;
                self.last_stage_sig = None;
                return self
                    .active_variant_idx
                    .and_then(|idx| self.config.variants.get(idx))
                    .and_then(|v| v.leave_phase.as_ref())
                    .map(|p| self.build_directive(p));
            }
            return None;
        }

        // 4. 采样当前阶段（phases 或 dwell_pool），按阶段签名边沿发射
        let variant_idx = self.active_variant_idx?;
        let variant = self.config.variants.get(variant_idx)?;

        let (stage_id, phase) =
            if self.elapsed_ms >= self.config.dwell_start_ms && !variant.dwell_pool.is_empty() {
                let interval = self.config.dwell_swap_interval_ms.max(500);
                let slot = ((self.elapsed_ms - self.config.dwell_start_ms) / interval) as usize;
                let idx = slot % variant.dwell_pool.len();
                (1000 + slot, &variant.dwell_pool[idx])
            } else {
                let mut acc_ms = 0u64;
                let mut picked = None;
                for (i, p) in variant.phases.iter().enumerate() {
                    let dur = p.duration_ms.unwrap_or(u64::MAX);
                    acc_ms = acc_ms.saturating_add(dur);
                    if self.elapsed_ms < acc_ms {
                        picked = Some((i, p));
                        break;
                    }
                }
                picked.or_else(|| {
                    variant
                        .phases
                        .last()
                        .map(|p| (variant.phases.len().saturating_sub(1), p))
                })?
            };

        let sig = (variant_idx, stage_id);
        if self.last_stage_sig == Some(sig) && phase.duration_ms.is_some() {
            return None;
        }
        self.last_stage_sig = Some(sig);

        Some(self.build_directive(phase))
    }
}
