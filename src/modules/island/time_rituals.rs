pub const DEFAULT_JSON: &str = r##"{
  "schema_version": 1,
  "id": "time_rituals",
  "name": "饭点、跨零点与周一五节律彩蛋",
  "trigger_domain": "time_ritual",
  "form": "scheduled_pool",
  "priority": "ambient",
  "auto_random": true,
  "allowed_styles": [
    "playful",
    "balanced"
  ],
  "avoid_repeat": true,
  "trigger_mode": "interval",
  "interval_ms_by_style": {
    "playful": 30000,
    "balanced": 90000
  },
  "cooldown_ms": 30000,
  "guard": {
    "all": [
      {
        "signal": "video_playing",
        "op": "==",
        "value": false
      },
      {
        "signal": "foreground_fullscreen",
        "op": "==",
        "value": false
      },
      {
        "signal": "avoidance_covered",
        "op": "==",
        "value": false
      }
    ]
  },
  "variants": [
    {
      "variant_id": "lunch_chewing",
      "name": "午饭干饭彩蛋",
      "weight": 12,
      "daily_limit": 1,
      "cooldown_ms": 3600000,
      "when": {
        "signal": "local_minute",
        "op": "between",
        "value": [
          720,
          750
        ]
      },
      "phases": [
        {
          "expression": "chewing",
          "gesture": "none",
          "fx": "sparkle",
          "duration_ms": 3000,
          "bubbles": [
            "干饭时间!",
            "午饭吃啥?"
          ]
        }
      ]
    },
    {
      "variant_id": "dinner_chewing",
      "name": "晚饭干饭彩蛋",
      "weight": 12,
      "daily_limit": 1,
      "cooldown_ms": 3600000,
      "when": {
        "signal": "local_minute",
        "op": "between",
        "value": [
          1080,
          1110
        ]
      },
      "phases": [
        {
          "expression": "chewing",
          "gesture": "none",
          "fx": "sparkle",
          "duration_ms": 3000,
          "bubbles": [
            "该吃晚饭啦"
          ]
        }
      ]
    },
    {
      "variant_id": "midnight_coffee",
      "name": "跨零点熬夜咖啡",
      "weight": 15,
      "daily_limit": 1,
      "cooldown_ms": 3600000,
      "when": {
        "signal": "local_minute",
        "op": "between",
        "value": [
          0,
          5
        ]
      },
      "phases": [
        {
          "expression": "coffee",
          "gesture": "wave",
          "fx": "steam",
          "duration_ms": 3000,
          "bubbles": [
            "新的一天",
            "熬夜加杯咖啡"
          ]
        }
      ]
    },
    {
      "variant_id": "monday_yawn",
      "name": "周一上午犯困",
      "weight": 8,
      "daily_limit": 2,
      "cooldown_ms": 1800000,
      "when": {
        "all": [
          {
            "signal": "weekday",
            "op": "==",
            "value": 1
          },
          {
            "signal": "local_minute",
            "op": "between",
            "value": [
              540,
              690
            ]
          }
        ]
      },
      "phases": [
        {
          "expression": "yawn",
          "gesture": "stretch",
          "fx": "zzz",
          "duration_ms": 2600,
          "bubbles": [
            "周一好困…"
          ]
        }
      ]
    },
    {
      "variant_id": "friday_countdown",
      "name": "周五下班前倒计时",
      "weight": 12,
      "daily_limit": 2,
      "cooldown_ms": 900000,
      "when": {
        "all": [
          {
            "signal": "weekday",
            "op": "==",
            "value": 5
          },
          {
            "signal": "local_minute",
            "op": "between",
            "value": [
              1050,
              1080
            ]
          }
        ]
      },
      "phases": [
        {
          "expression": "offwork",
          "gesture": "clap",
          "fx": "sparkle",
          "duration_ms": 2800,
          "bubbles": [
            "快下班啦!",
            "周末要来咯"
          ]
        }
      ]
    }
  ]
}"##;

// 饭点、跨零点与周一五节律彩蛋事件线 (`scheduled_pool`)。
// 对应配置: `time_rituals.timeline.json`

use lumi_core::config::RobotCompanionStyle;

use super::timeline_registry::{IslandTimeline, TimelineContext, TimelineDirective};

#[derive(Default)]
pub(crate) struct TimeRitualsController {
    last_minute: Option<u16>,
    interval_acc_ms: u64,
    cooldown_left_ms: u64,
    lunch_count: u8,
    dinner_count: u8,
    midnight_count: u8,
    monday_count: u8,
    friday_count: u8,
    greeted: bool,
    focus_block: u32,
}

impl TimeRitualsController {
    fn reset_daily_if_wrapped(&mut self, local_minute: u16) {
        if self.last_minute.is_some_and(|prev| local_minute < prev) {
            self.lunch_count = 0;
            self.dinner_count = 0;
            self.midnight_count = 0;
            self.monday_count = 0;
            self.friday_count = 0;
            self.greeted = false;
        }
        self.last_minute = Some(local_minute);
    }
}

impl IslandTimeline for TimeRitualsController {
    fn id(&self) -> &'static str {
        "time_rituals"
    }

    fn trigger_domain(&self) -> &'static str {
        "time_ritual"
    }

    fn auto_random(&self) -> bool {
        true
    }

    fn tick(&mut self, dt_ms: u64, ctx: &TimelineContext) -> Option<TimelineDirective> {
        self.reset_daily_if_wrapped(ctx.local_minute);
        self.cooldown_left_ms = self.cooldown_left_ms.saturating_sub(dt_ms);

        let interval_ms = match ctx.companion_style {
            RobotCompanionStyle::Playful => 30_000,
            RobotCompanionStyle::Balanced => 90_000,
            RobotCompanionStyle::Quiet => return None,
        };

        if ctx.dnd_enabled
            || ctx.video_playing
            || ctx.foreground_fullscreen
        {
            return None;
        }

        self.interval_acc_ms = self.interval_acc_ms.saturating_add(dt_ms);
        if self.interval_acc_ms < interval_ms || self.cooldown_left_ms > 0 {
            return None;
        }
        self.interval_acc_ms = 0;

        let m = ctx.local_minute;
        if (0..=5).contains(&m) && self.midnight_count < 1 {
            self.midnight_count += 1;
            self.cooldown_left_ms = 30_000;
            return Some(
                TimelineDirective::from_stage("coffee", "ambient", Some(3_000))
                    .with_intent(lumi_island::BubbleIntent::TimeLateNight, "熬夜加杯咖啡"),
            );
        }
        if (720..=750).contains(&m) && self.lunch_count < 1 {
            self.lunch_count += 1;
            self.cooldown_left_ms = 30_000;
            return Some(
                TimelineDirective::from_stage("chewing", "ambient", Some(3_000))
                    .with_intent(lumi_island::BubbleIntent::TimeNoon, "干饭时间!"),
            );
        }
        if (1080..=1110).contains(&m) && self.dinner_count < 1 {
            self.dinner_count += 1;
            self.cooldown_left_ms = 30_000;
            return Some(
                TimelineDirective::from_stage("chewing", "ambient", Some(3_000))
                    .with_intent(lumi_island::BubbleIntent::TimeEvening, "该吃晚饭啦"),
            );
        }
        if ctx.weekday == 1 && (540..=690).contains(&m) && self.monday_count < 2 {
            self.monday_count += 1;
            self.cooldown_left_ms = 1_800_000;
            return Some(
                TimelineDirective::from_stage("yawn", "ambient", Some(2_600))
                    .with_intent(lumi_island::BubbleIntent::TimeMonday, "周一好困…"),
            );
        }
        if ctx.weekday == 5 && (1050..=1080).contains(&m) && self.friday_count < 2 {
            self.friday_count += 1;
            self.cooldown_left_ms = 900_000;
            return Some(
                TimelineDirective::from_stage("offwork", "ambient", Some(2_800))
                    .with_intent(lumi_island::BubbleIntent::TimeOffWork, "快下班啦!"),
            );
        }

        if ctx.bubbles_enabled {
            if !self.greeted && (360..720).contains(&m) {
                self.greeted = true;
                return Some(
                    TimelineDirective::from_stage("happy", "ambient", Some(2400))
                        .with_intent(lumi_island::BubbleIntent::TimeMorning, "早呀"),
                );
            }
            let block = ctx.active_streak_secs / 2700;
            let previous = std::mem::replace(&mut self.focus_block, block);
            if block > previous {
                return Some(
                    TimelineDirective::from_stage("stretch", "ambient", Some(2400))
                        .with_intent(lumi_island::BubbleIntent::FocusStreak, "休息一下吧"),
                );
            }
        }
        None
    }
}
