//! 私人约定只进当前人格的加密资料，不参加事实检索、对话摘要和模型请求。
use chrono::{Local, NaiveDateTime, TimeZone};
use serde::{Deserialize, Serialize};

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Agenda {
    pub paused: bool,
    pub suggest: bool,
    pub items: Vec<Appointment>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Appointment {
    pub topic: String,
    pub event: i64,
    pub follow: i64,
    pub cheer: Option<i64>,
    pub encouraged: bool,
    pub asked: bool,
    pub done: bool,
}

fn parse(s: &str) -> Result<i64, String> {
    let local = NaiveDateTime::parse_from_str(s.trim(), "%Y-%m-%d %H:%M")
        .map_err(|_| "请按年-月-日 时:分填写完整时间")?;
    Local
        .from_local_datetime(&local)
        .single()
        .map(|t| t.timestamp_millis())
        .ok_or_else(|| "本地时间不存在或有歧义，请换一个时间".into())
}
impl Appointment {
    pub fn new(
        topic: &str,
        event: &str,
        cheer: &str,
        follow: &str,
        now: i64,
    ) -> Result<Self, String> {
        let topic = topic.trim();
        if !(1..=80).contains(&topic.chars().count()) {
            return Err("请填写 1 至 80 字的约定".into());
        }
        let event = parse(event)?;
        let follow = parse(follow)?;
        let cheer = (!cheer.trim().is_empty())
            .then(|| parse(cheer))
            .transpose()?;
        if follow <= event || follow <= now {
            return Err("回访时间须晚于事项和当前时间".into());
        }
        if cheer.is_some_and(|t| t >= event || t <= now) {
            return Err("鼓劲时间须晚于现在且早于事项".into());
        }
        Ok(Self {
            topic: topic.into(),
            event,
            follow,
            cheer,
            encouraged: false,
            asked: false,
            done: false,
        })
    }
    fn next(&self, now: i64) -> Option<(i64, bool)> {
        if self.done || self.asked {
            return None;
        }
        if !self.encouraged
            && now < self.event
            && let Some(t) = self.cheer
        {
            return Some((t, true));
        }
        Some((self.follow, false))
    }
    pub fn label(&self, now: i64) -> String {
        use crate::chat_memory::date;
        let stage = if self.done {
            "已结束"
        } else if self.asked {
            "已回访"
        } else if self.follow <= now {
            "等待回访"
        } else {
            "约定中"
        };
        let mut text = format!(
            "{} · {}\n事项 {}　回访 {}",
            stage,
            self.topic,
            date(self.event),
            date(self.follow)
        );
        if let Some(t) = self.cheer {
            text.push_str(&format!("　鼓劲 {}", date(t)));
        }
        text
    }
}
impl Agenda {
    pub fn next(&self, now: i64) -> Option<(i64, usize, bool)> {
        if self.paused {
            return None;
        }
        self.items
            .iter()
            .enumerate()
            .filter_map(|(i, v)| v.next(now).map(|(t, c)| (t, i, c)))
            .min()
    }
    pub fn change(&mut self, op: &str, i: usize, now: i64) -> Result<(), String> {
        match op {
            "plan-pause" => self.paused = !self.paused,
            "plan-suggest" => self.suggest = !self.suggest,
            "plan-clear" => self.items.clear(),
            "plan-delete" if i < self.items.len() => {
                self.items.remove(i);
            }
            "plan-end" if i < self.items.len() => self.items[i].done = true,
            "plan-later" if i < self.items.len() => {
                let v = &mut self.items[i];
                if v.done || !v.asked {
                    return Err("请在回访后使用稍后，其他时间可选择改期".into());
                }
                v.follow = now + 3_600_000;
                v.asked = false;
            }
            _ => return Err("请刷新约定后重试".into()),
        }
        Ok(())
    }
}

/// 只识别明确日期，建议保留为草稿，由用户确认事项和两个时刻。
pub fn suggestion(q: &str) -> Option<String> {
    let date = Local::now().date_naive();
    let day = if q.contains("后天") {
        date.succ_opt()?.succ_opt()?
    } else if q.contains("明天") {
        date.succ_opt()?
    } else if q.contains("今天") {
        date
    } else {
        q.as_bytes()
            .windows(10)
            .filter_map(|w| std::str::from_utf8(w).ok())
            .find_map(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())?
    };
    Some(format!("{day} "))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn agenda() -> Agenda {
        let item = Appointment::new(
            "面试",
            "2030-01-01 15:00",
            "2030-01-01 14:30",
            "2030-01-01 18:00",
            0,
        )
        .unwrap();
        Agenda {
            items: vec![item],
            ..Default::default()
        }
    }
    #[test]
    fn sleep_skips_cheer_and_asked_survives_restart() {
        let mut a = agenda();
        let v = &a.items[0];
        assert_eq!(a.next(0), Some((v.cheer.unwrap(), 0, true)));
        assert_eq!(a.next(v.event), Some((v.follow, 0, false)));
        a.items[0].asked = true;
        let restored: Agenda = serde_json::from_slice(&serde_json::to_vec(&a).unwrap()).unwrap();
        assert!(restored.next(i64::MAX).is_none());
    }
    #[test]
    fn reject_invalid_and_pause() {
        assert!(Appointment::new("x", "2030-02-30 15:00", "", "2030-03-01 16:00", 0).is_err());
        let mut a = agenda();
        a.change("plan-pause", 0, 0).unwrap();
        assert_eq!(a.next(0), None);
        assert!(suggestion("明天去面试").is_some());
        assert!(suggestion("以后再说").is_none());
    }
}
