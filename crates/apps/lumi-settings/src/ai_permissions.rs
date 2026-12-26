//! AI 调度页只传插件身份快照与限额。宿主负责核验授权，账本和管道只在后台访问。
use crate::{AiGrantRow, Settings, SettingsCenter, controller::model, extensions};
use lumi_core::ai_usage::{
    UsageKind,
    shared::{self, DailyUsage},
};
use lumi_core::config::BUBBLE_AI_PRESETS;
use serde_json::{Value, json};
use slint::ComponentHandle;

fn limits(day: &str, rpm: &str) -> Option<(u64, u32)> {
    let day = day.trim().parse().ok()?;
    let rpm = rpm.trim().parse().ok()?;
    ((1..=10_000_000).contains(&day) && (1..=60).contains(&rpm)).then_some((day, rpm))
}

fn totals(data: &DailyUsage) -> (String, String) {
    let (mut total, mut plugins, mut bubbles) = (0u64, 0u64, 0u64);
    for (key, c) in &data.sources {
        total = total.saturating_add(c.tokens);
        if key.starts_with("plugin:") {
            plugins = plugins.saturating_add(c.tokens);
        }
        if key == UsageKind::L2.label() || key == UsageKind::L3.label() {
            bubbles = bubbles.saturating_add(c.tokens);
        }
    }
    let chat = data
        .sources
        .get(UsageKind::Chat.label())
        .map_or(0, |c| c.tokens);
    let other = total
        .saturating_sub(chat)
        .saturating_sub(bubbles)
        .saturating_sub(plugins);
    (
        format!("今日用量 · 约 {total} Token"),
        format!("陪伴聊天 {chat}　气泡 {bubbles}　插件 {plugins}　其他 {other}"),
    )
}

fn row(v: &Value, data: Option<&DailyUsage>) -> AiGrantRow {
    let text = |k: &str| v[k].as_str().unwrap_or_default();
    let id = text("id");
    let g = &v["grant"];
    let day = g["day"].as_u64().unwrap_or(2000);
    let rpm = g["rpm"].as_u64().unwrap_or(6);
    let active = v["active"] == true;
    let ready = v["ready"] == true;
    let state = if !active {
        "已停用 · "
    } else if !ready {
        "未就绪 · "
    } else {
        ""
    };
    let used = match data {
        None => "用量未知".to_owned(),
        Some(d) => match d.sources.get(&format!("plugin:{id}")) {
            Some(c) if c.reserved > 0 => format!("{}（另预留 {}）", c.tokens, c.reserved),
            Some(c) => c.tokens.to_string(),
            None => "0".into(),
        },
    };
    let route = g["route"].as_str().unwrap_or("");
    let route = BUBBLE_AI_PRESETS
        .iter()
        .position(|p| p.id == route)
        .map_or(0, |i| i as i32 + 1);
    let stats = data
        .and_then(|d| d.sources.get(&format!("plugin:{id}")))
        .map(|c| {
            let total = c.succeeded.saturating_add(c.failed);
            if total == 0 {
                return "暂无调用记录".to_owned();
            }
            let last = if c.failed == 0 {
                String::new()
            } else {
                format!(" · 最近失败：{}", c.last_failure)
            };
            format!(
                "成功 {} · 失败 {} · 成功率 {:.0}%{last}",
                c.succeeded,
                c.failed,
                c.succeeded as f64 * 100. / total as f64
            )
        })
        .unwrap_or_else(|| {
            if data.is_some() {
                "暂无调用记录".into()
            } else {
                "统计不可用".into()
            }
        });
    let pending = v["probe"]["pending"] == true;
    let probe = v["probe"]["message"]
        .as_str()
        .map(|m| format!("\n{m}"))
        .unwrap_or_default();
    AiGrantRow {
        route,
        pending,
        plugin_id: id.into(),
        fingerprint: text("identity").into(),
        label: format!("{} {}", text("name"), text("version")).into(),
        detail: format!("{state}{used} / {day} Token · {rpm} 次/分钟\n{stats}{probe}").into(),
        day: day.to_string().into(),
        rpm: rpm.to_string().into(),
        active,
        ready,
        allowed: g.is_object(),
    }
}

pub(super) fn bind(ui: &SettingsCenter) {
    let weak = ui.as_weak();
    ui.global::<Settings>()
        .on_ai_policy(move |op, id, identity| {
            let Some(ui) = weak.upgrade() else { return };
            let s = ui.global::<Settings>();
            if s.get_ai_policy_busy() {
                return;
            }
            let mut args = json!({"op":op.as_str(),"id":id.as_str(),"identity":identity.as_str()});
            if op == "save" {
                let Some((day, rpm)) = limits(&s.get_ai_day(), &s.get_ai_rpm()) else {
                    s.invoke_notify_status("请输入有效的每日额度和每分钟调用次数".into());
                    return;
                };
                let index = s.get_ai_route();
                args["route"] = json!(if index == 0 {
                    ""
                } else if let Some(p) = BUBBLE_AI_PRESETS.get((index - 1) as usize) {
                    p.id
                } else {
                    return;
                });
                args["day"] = json!(day);
                args["rpm"] = json!(rpm);
            }
            let op = op.to_string();
            s.set_ai_policy_busy(true);
            let weak = ui.as_weak();
            if std::thread::Builder::new()
                .name("ai-permissions".into())
                .spawn(move || {
                    let result = extensions::request("ai_policy", args);
                    let usage = shared::today();
                    let _ = slint::invoke_from_event_loop(move || {
                        let Some(ui) = weak.upgrade() else { return };
                        let s = ui.global::<Settings>();
                        s.set_ai_policy_busy(false);
                        let (title, detail) = usage.as_ref().map(totals).unwrap_or_else(|_| {
                            ("今日用量暂不可用".into(), "请检查共享账本或稍后刷新".into())
                        });
                        s.set_ai_today(title.into());
                        s.set_ai_breakdown(detail.into());
                        let Some(rows) = result.as_ref().ok().and_then(|v| v["rows"].as_array())
                        else {
                            s.set_ai_policy_note(
                                "无法读取插件权限，请确认宿主正在运行并刷新。".into(),
                            );
                            if op != "list" {
                                s.invoke_notify_status(
                                    "操作未确认，请刷新后检查插件状态和限额".into(),
                                );
                            }
                            return;
                        };
                        if rows.iter().any(|v| v["probe"]["pending"] == true)
                            || (op == "start"
                                && rows.iter().any(|v| v["active"] == true && v["ready"] != true))
                        {
                            let weak = ui.as_weak();
                            slint::Timer::single_shot(
                                std::time::Duration::from_secs(1),
                                move || {
                                    if let Some(ui) = weak.upgrade() {
                                        ui.global::<Settings>().invoke_ai_policy(
                                            "list".into(),
                                            "".into(),
                                            "".into(),
                                        );
                                    }
                                },
                            );
                        }
                        s.set_ai_grants(model(
                            rows.iter().map(|v| row(v, usage.as_ref().ok())).collect(),
                        ));
                        s.set_ai_policy_note(
                            if rows.is_empty() {
                                "暂无声明 AI 调用能力的已安装插件"
                            } else {
                                ""
                            }
                            .into(),
                        );
                        if op == "save" {
                            s.set_ai_editor_open(false);
                        }
                        let message = match op.as_str() {
                            "save" => "插件授权已保存",
                            "revoke" => "已撤销插件授权",
                            "stop" => "插件已停用，已保留 AI 授权",
                            "start" => "插件已启用，正在启动",
                            _ => return,
                        };
                        s.invoke_notify_status(message.into());
                    });
                })
                .is_err()
            {
                s.set_ai_policy_busy(false);
                s.invoke_notify_status("无法启动授权管理任务".into());
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ai_permissions_limits_and_totals() {
        assert_eq!(limits("2000", "6"), Some((2000, 6)));
        for (day, rpm) in [
            ("", "1"),
            ("0", "1"),
            ("1", "61"),
            ("10000001", "1"),
            ("1", "-1"),
        ] {
            assert!(limits(day, rpm).is_none());
        }
        let mut daily = DailyUsage::default();
        daily
            .sources
            .entry("plugin:demo".into())
            .or_default()
            .tokens = 100;
        daily
            .sources
            .entry(UsageKind::L2.label().into())
            .or_default()
            .tokens = 30;
        assert!(totals(&daily).0.contains("130"));
        let r = row(
            &json!({"id":"demo","active":true,"ready":true,"grant":{"day":400,"rpm":2}}),
            Some(&daily),
        );
        assert!(r.allowed && r.detail.contains("100 / 400"));
        let counts = daily.sources.get_mut("plugin:demo").unwrap();
        counts.succeeded = 3;
        counts.failed = 1;
        counts.last_failure = "模型繁忙".to_string();
        let routed = row(
            &json!({"id":"demo","grant":{"route":"zhipu"},"probe":{"pending":true}}),
            Some(&daily),
        );
        assert_eq!(BUBBLE_AI_PRESETS[routed.route as usize - 1].id, "zhipu");
        assert!(
            routed.pending && routed.detail.contains("75%") && routed.detail.contains("模型繁忙")
        );
    }

    #[test]
    fn ai_permissions_page_and_dialog_render() {
        use slint::platform::{Key, WindowEvent};
        let window = crate::controller::tests::test_settings_window();
        let ui = SettingsCenter::new().unwrap();
        let s = ui.global::<Settings>();
        // 拦截管道回调，避免单元测试接触真实宿主或用户账本。
        s.on_ai_policy(|_, _, _| {});
        s.set_page(13);
        s.set_ai_today("今日用量 · 约 1420 Token".into());
        s.set_ai_breakdown("陪伴聊天 900　气泡 320　插件 200　其他 0".into());
        s.set_ai_policy_note("暂无声明 AI 调用能力的已安装插件".into());
        ui.show().unwrap();
        ui.window()
            .dispatch_event(WindowEvent::WindowActiveChanged(true));

        let render = |label: &str, w: u32, h: u32| {
            window.set_size(slint::PhysicalSize::new(w, h));
            slint::platform::update_timers_and_animations();
            let mut pixels = vec![slint::Rgb8Pixel::default(); (w * h) as usize];
            ui.window().request_redraw();
            window.draw_if_needed(|r| {
                r.render(&mut pixels, w as usize);
            });
            crate::controller::tests::capture_persona_frame(label, w, h, &pixels);
        };

        // 1. 空状态页面渲染
        render("ai-perms-empty", 1040, 760);

        // 2. 有插件行 + 打开授权弹窗
        let sample_row = AiGrantRow {
            route: 0,
            pending: false,
            plugin_id: "demo-translator".into(),
            fingerprint: "abc123".into(),
            label: "翻译助手 1.0.0".into(),
            detail:
                "200 / 2000 Token · 6 次/分钟\n成功 3 · 失败 1 · 成功率 75% · 最近失败：模型繁忙"
                    .into(),
            day: "2000".into(),
            rpm: "6".into(),
            active: true,
            ready: true,
            allowed: true,
        };
        s.set_ai_policy_note("".into());
        s.set_ai_route_names(model(vec![
            "跟随默认渠道".into(),
            "智谱 · GLM-4.7-Flash".into(),
        ]));
        s.set_ai_grants(model(vec![sample_row.clone()]));
        render("ai-perms-rows", 1040, 760);

        s.set_ai_route(1);
        s.set_ai_draft(sample_row);
        s.set_ai_day("2000".into());
        s.set_ai_rpm("6".into());
        s.set_ai_editor_open(true);
        render("ai-perms-dialog", 1040, 760);
        render("ai-perms-dialog-compact", 820, 620);

        // 按 Escape 关闭弹窗
        ui.window().dispatch_event(WindowEvent::KeyPressed {
            text: Key::Escape.into(),
        });
        ui.window().dispatch_event(WindowEvent::KeyReleased {
            text: Key::Escape.into(),
        });
        slint::platform::update_timers_and_animations();
        assert!(!s.get_ai_editor_open(), "Escape 应关闭授权弹窗");
    }
}
