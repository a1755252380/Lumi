use super::*;
use lumi_core::desktop_layout::{COUNT, CountdownItem, Todo};
use std::time::Instant;
#[derive(Default)]
pub(super) struct Controls {
    previews: std::collections::VecDeque<(String, String, Instant, AppConfig)>,
    undo: Option<(AppConfig, AppConfig)>,
}
fn change(c: &mut AppConfig, q: &str) -> Result<String, String> {
    let w = &mut c.widgets;
    match q {
        "精简桌面" => {
            let slots = w.slots();
            let mut selected = vec![];
            for i in 0..w.slot_count() {
                if slots[i] && matches!(w.kind(i), 2 | 5 | 6) && !w.card(i).locked {
                    selected.push(format!("{}（组件{i}）", w.slot_name(i)));
                    w.set_slot(i, false);
                }
            }
            if selected.is_empty() {
                return Err("当前没有适合收起的未锁定天气、硬件或外设组件。".into());
            }
            return Ok(format!(
                "将隐藏{}，其他组件和数据不变。可用「撤销设置」恢复",
                selected.join("、")
            ));
        }
        "调整时钟:缩小" | "调整时钟:放大" => {
            let slots = w.slots();
            let ids = (0..w.slot_count())
                .filter(|i| slots[*i] && w.kind(*i) == 0)
                .collect::<Vec<_>>();
            let [i] = ids.as_slice() else {
                if ids.is_empty() {
                    return Err("当前没有显示时钟组件。".into());
                }
                return Err(format!(
                    "请选择时钟 {}，例如「组件{} 缩放90」。",
                    ids.iter()
                        .map(|i| format!("组件{i}"))
                        .collect::<Vec<_>>()
                        .join("、"),
                    ids[0]
                ));
            };
            if w.card(*i).locked {
                return Err("时钟已锁定。".into());
            }
            let current = (w.scale(*i) * 100.).round() as u32;
            let new = if q.ends_with("缩小") {
                current.saturating_sub(10).max(60)
            } else {
                (current + 10).min(180)
            };
            if new == current {
                return Err("已达到时钟缩放边界。".into());
            }
            if *i == 0 {
                w.clock_scale = new
            } else {
                w.card_mut(*i).scale = new
            }
            return Ok(format!("时钟（组件{i}）从 {current}% 调到 {new}%"));
        }
        "开启Dock" | "关闭Dock" => c.dock.enabled = q.starts_with("开启"),
        "开启灵动岛" | "关闭灵动岛" => c.island.enabled = q.starts_with("开启"),
        "切换深色" | "切换浅色" | "跟随系统" => {
            c.island.theme_mode = match q {
                "切换深色" => "dark",
                "切换浅色" => "light",
                _ => "auto",
            }
            .into()
        }
        _ => {
            let (i, cmd) = if let Some(s) = q.strip_prefix("组件") {
                let (a, b) = s.split_once(' ').ok_or("例如：组件5 隐藏")?;
                (a.parse::<usize>().map_err(|_| "组件编号错误")?, b)
            } else if q.ends_with("待办") || q.starts_with("完成待办") || q.starts_with("重开待办")
            {
                (7, q)
            } else if q.starts_with("倒数日") {
                (3, q)
            } else {
                return Err("请指定组件编号".into());
            };
            if i >= w.slot_count() || w.card(i).locked {
                return Err("组件不存在或已锁定".into());
            }
            let kind = w.kind(i);
            match cmd {
                "显示" | "隐藏" => w.set_slot(i, cmd == "显示"),
                s if s.starts_with("透明度") => {
                    let material = &w.card(i).material;
                    let effective = if material == "follow" {
                        &w.material
                    } else {
                        material
                    };
                    if lumi_core::config::normalize_surface_material_key(effective) == "borderless"
                    {
                        return Err("无界材质没有背景不透明度".into());
                    }
                    w.card_mut(i).opacity = s
                        .trim_start_matches("透明度")
                        .parse()
                        .ok()
                        .filter(|v| (30..=100).contains(v))
                        .ok_or("范围 30–100")?
                }
                s if s.starts_with("缩放") => {
                    let n = s
                        .trim_start_matches("缩放")
                        .parse()
                        .ok()
                        .filter(|v| (80..=150).contains(v))
                        .ok_or("范围 80–150")?;
                    if i == 0 {
                        w.clock_scale = n
                    } else {
                        w.card_mut(i).scale = n
                    }
                }
                "居中" => w.card_mut(i).center = Some([5000, 5000]),
                s if s.starts_with("移动到 ") => {
                    let (x, y) = s
                        .trim_start_matches("移动到 ")
                        .split_once(' ')
                        .ok_or("例如：移动到 50 50，表示屏幕中心")?;
                    let pct = |s: &str| {
                        s.parse::<i32>()
                            .ok()
                            .filter(|v| (0..=100).contains(v))
                            .map(|v| v * 100)
                            .ok_or("百分比范围 0–100")
                    };
                    w.card_mut(i).center = Some([pct(x)?, pct(y)?])
                }
                s if kind == 7 => {
                    let todos = if i == 7 {
                        &mut w.todos
                    } else {
                        &mut w.instances[i - COUNT].todos
                    };
                    if let Some(text) = s
                        .strip_prefix('把')
                        .and_then(|s| s.strip_suffix("加到待办"))
                    {
                        if text.is_empty() || text.chars().count() > 80 || todos.len() >= 32 {
                            return Err("请检查待办标题或清理列表".into());
                        }
                        todos.push(Todo {
                            text: text.into(),
                            done: false,
                            ..Default::default()
                        })
                    } else {
                        let title = s
                            .strip_prefix("完成待办")
                            .or_else(|| s.strip_prefix("重开待办"))
                            .ok_or("请指定待办名称")?;
                        let mut items = todos.iter_mut().filter(|t| t.text == title);
                        let t = items.next().ok_or("没找到这条待办")?;
                        if items.next().is_some() {
                            return Err("有同名待办，请在桌面选择".into());
                        }
                        t.done = s.starts_with("完成");
                    }
                }
                s if kind == 3 => {
                    let (date, title) = s
                        .strip_prefix("倒数日 ")
                        .and_then(|s| s.split_once(' '))
                        .ok_or("请输入 倒数日 YYYY-MM-DD 标题")?;
                    NaiveDate::parse_from_str(date, "%Y-%m-%d").map_err(|_| "日期无效")?;
                    if title.is_empty() || title.chars().count() > 40 {
                        return Err("标题长度应为 1–40 字".into());
                    }
                    if i == 3 {
                        w.countdown_items = w.normalized_countdown_items();
                        w.countdown_items.push(CountdownItem {
                            title: title.into(),
                            target_date: date.into(),
                        });
                        w.countdown_active_index = w.countdown_items.len() - 1;
                        w.sync_active_countdown_fields()
                    } else {
                        let x = &mut w.instances[i - COUNT];
                        x.title = title.into();
                        x.target = date.into()
                    }
                }
                _ => return Err("此组件不支持该操作".into()),
            }
            return Ok(format!(
                "桌面 · {}（组件{i}）将执行 {cmd}，内容可能公开显示",
                w.slot_name(i)
            ));
        }
    }
    Ok(format!("将执行 {q}"))
}
impl Controls {
    // 独立窗口与设置中心可同时预览。每个进程只保留最新一份，确认时仍核对完整配置。
    fn remember(&mut self, key: &str, op: &str, base: AppConfig) {
        let owner = key.split_once('-').map(|x| x.0);
        self.previews.retain(|(k, _, at, _)| {
            at.elapsed().as_secs() < 120
                && !owner.is_some_and(|pid| k.split_once('-').is_some_and(|x| x.0 == pid))
        });
        self.previews
            .push_front((key.into(), op.into(), Instant::now(), base));
        self.previews.truncate(2);
    }

    fn consume(&mut self, key: &str, q: &str, old: &AppConfig) -> Result<(), String> {
        let i = self
            .previews
            .iter()
            .position(|x| x.0 == key)
            .ok_or("请重新预览")?;
        let (_, op, at, base) = self.previews.remove(i).ok_or("请重新预览")?;
        if at.elapsed().as_secs() >= 120 || &base != old || op != q {
            return Err("预览已过期，请重新操作".into());
        }
        Ok(())
    }

    pub fn handle(&mut self, v: &Value, events: &EventSink) -> Option<Result<Value, String>> {
        let q = v["q"].as_str()?;
        if ![
            "精简桌面",
            "调整时钟:",
            "组件",
            "倒数日 ",
            "开启Dock",
            "关闭Dock",
            "开启灵动岛",
            "关闭灵动岛",
            "切换深色",
            "切换浅色",
            "跟随系统",
            "撤销设置",
            "查看设置",
            "查看待办",
            "完成待办",
            "重开待办",
        ]
        .iter()
        .any(|s| q.starts_with(s))
            && !q.ends_with("加到待办")
        {
            return None;
        }
        Some(self.apply(q, v, events))
    }
    fn apply(&mut self, q: &str, v: &Value, events: &EventSink) -> Result<Value, String> {
        let p = AppConfig::path().map_err(|_| "路径不可用")?;
        let guard = std::fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(p.with_extension("widgets.lock"))
            .map_err(|_| "无法锁定设置")?;
        guard.try_lock().map_err(|_| "设置忙，请稍后重试")?;
        let old = AppConfig::load(&p).map_err(|_| "读取设置失败")?;
        let w = &old.widgets;
        if q == "查看设置" {
            return Ok(reply(format!(
                "Dock {} · 灵动岛 {} · {}\n{}",
                old.dock.enabled,
                old.island.enabled,
                old.island.theme_mode,
                (0..w.slot_count())
                    .map(|i| format!(
                        "组件{i} {} {}",
                        w.slot_name(i),
                        if w.slots()[i] { "显示" } else { "隐藏" }
                    ))
                    .collect::<Vec<_>>()
                    .join("\n")
            )));
        }
        if q == "查看待办" {
            return Ok(reply(
                (0..w.slot_count())
                    .filter(|i| w.kind(*i) == 7)
                    .map(|i| {
                        format!(
                            "组件{i} · {}",
                            w.projected(i)
                                .todos
                                .iter()
                                .enumerate()
                                .map(|(j, t)| format!(
                                    "{}. {} {}",
                                    j + 1,
                                    if t.done { "✓" } else { "○" },
                                    t.text
                                ))
                                .collect::<Vec<_>>()
                                .join("、")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
            ));
        }
        let mut next = old.clone();
        let msg = if q == "撤销设置" {
            let (before, after) = self.undo.as_ref().ok_or("没有可撤销的设置")?;
            if after != &old {
                return Err("设置已变化，无法安全撤销".into());
            }
            next = before.clone();
            "将撤销最近一次助手设置".into()
        } else {
            change(&mut next, q)?
        };
        if v["confirmed"] != true {
            self.remember(v["key"].as_str().ok_or("缺少请求标识")?, q, old);
            return Ok(json!({"text":format!("{msg}。确认执行？"),"confirm":true}));
        }
        self.consume(v["preview"].as_str().ok_or("请重新预览")?, q, &old)?;
        next.save_assistant(&p, &old).map_err(|e| e.to_string())?;
        self.undo = Some((old, next));
        events.send(LumiEvent::ConfigChanged);
        Ok(reply("已保存到本机设置，可输入「撤销设置」恢复。"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn assistant_two_windows_keep_separate_previews() {
        let mut controls = Controls::default();
        let mut cfg = AppConfig::default();
        controls.remember("11-1", "开启Dock", cfg.clone());
        controls.remember("22-1", "关闭Dock", cfg.clone());
        controls.remember("11-2", "切换深色", cfg.clone());
        assert!(controls.consume("11-1", "开启Dock", &cfg).is_err());
        assert!(controls.consume("22-1", "关闭Dock", &cfg).is_ok());
        assert!(controls.consume("22-1", "关闭Dock", &cfg).is_err());
        cfg.dock.enabled = !cfg.dock.enabled;
        assert!(controls.consume("11-2", "切换深色", &cfg).is_err());
    }
    #[test]
    fn assistant_compare_and_save() {
        let root = std::env::temp_dir().join(format!(
            "lumi-assistant-cas-{}",
            Local::now().timestamp_nanos_opt().unwrap()
        ));
        let p = root.join("config.toml");
        std::fs::create_dir_all(&root).unwrap();
        AppConfig::default().save(&p).unwrap();
        let original = AppConfig::load(&p).unwrap();
        let mut next = original.clone();
        next.widgets.card_mut(5).material = "mica".into();
        change(&mut next, "组件5 透明度75").unwrap();
        next.save_assistant(&p, &original).unwrap();
        let mut manual = AppConfig::load(&p).unwrap();
        assert_eq!(manual.widgets.card(5).opacity, 75);
        manual.widgets.card_mut(5).opacity = 88;
        manual.save(&p).unwrap();
        assert!(original.save_assistant(&p, &next).is_err());
        assert_eq!(AppConfig::load(&p).unwrap().widgets.card(5).opacity, 88);
        std::fs::remove_dir_all(root).unwrap()
    }
    #[test]
    fn assistant_layout_plan_respects_locks_and_ambiguity() {
        let mut c = AppConfig::default();
        c.widgets.set_slot(0, true);
        c.widgets.clock_scale = 100;
        change(&mut c, "调整时钟:缩小").unwrap();
        assert_eq!(c.widgets.clock_scale, 90);
        c.widgets.duplicate(0).unwrap();
        assert!(change(&mut c, "调整时钟:缩小").is_err());
        c.widgets.set_slot(5, true);
        c.widgets.set_slot(2, true);
        c.widgets.card_mut(2).locked = true;
        change(&mut c, "精简桌面").unwrap();
        assert!(!c.widgets.slots()[5] && c.widgets.slots()[2] && c.widgets.slots()[0]);
    }
    #[test]
    fn assistant_instances() {
        let mut cfg = AppConfig::default();
        change(&mut cfg, "把牛奶加到待办").unwrap();
        let copy = cfg.widgets.duplicate(7).unwrap();
        change(&mut cfg, &format!("组件{copy} 完成待办牛奶")).unwrap();
        assert!(!cfg.widgets.todos[0].done);
        assert!(cfg.widgets.projected(copy).todos[0].done);
        cfg.widgets.card_mut(copy).locked = true;
        assert!(change(&mut cfg, &format!("组件{copy} 隐藏")).is_err());
        assert!(change(&mut cfg, "倒数日 2027-02-29 生日").is_err());
        change(&mut cfg, "倒数日 2027-03-01 生日").unwrap();
        assert_eq!(cfg.widgets.countdown_title, "生日");
    }
}
