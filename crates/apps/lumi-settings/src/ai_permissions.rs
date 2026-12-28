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

/// 汇总今日用量分项 Token 数（总计、陪伴聊天、气泡、插件、其他）。
fn usage_metrics(data: &DailyUsage) -> (u64, u64, u64, u64, u64) {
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
    (total, chat, bubbles, plugins, other)
}

fn format_quota_short(value: u64) -> String {
    if value >= 1000 && value.is_multiple_of(1000) {
        format!("{}k", value / 1000)
    } else {
        value.to_string()
    }
}

fn totals(data: &DailyUsage) -> (String, String) {
    let (total, chat, bubbles, plugins, other) = usage_metrics(data);
    (
        format!("今日用量 · 约 {total} Token"),
        format!("陪伴聊天 {chat}　气泡 {bubbles}　插件 {plugins}　其他 {other}"),
    )
}

fn row(v: &Value, data: Option<&DailyUsage>) -> AiGrantRow {
    let text = |k: &str| v[k].as_str().unwrap_or_default();
    let id = text("id");
    let name = text("name");
    let version = text("version");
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
    let used_tokens = data
        .and_then(|d| d.sources.get(&format!("plugin:{id}")))
        .map_or(0, |c| c.tokens);
    let used = match data {
        None => "用量未知".to_owned(),
        Some(d) => match d.sources.get(&format!("plugin:{id}")) {
            Some(c) if c.reserved > 0 => format!("{}（另预留 {}）", c.tokens, c.reserved),
            Some(c) => c.tokens.to_string(),
            None => "0".into(),
        },
    };
    let used_text = if data.is_none() {
        "未知".to_owned()
    } else {
        format_quota_short(used_tokens)
    };
    let quota_ratio = if day == 0 || used_tokens == 0 {
        0.0
    } else {
        (used_tokens as f32 / day as f32).clamp(0.04, 1.0)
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
    let probe_text = v["probe"]["message"].as_str().unwrap_or_default().to_owned();
    let probe = if probe_text.is_empty() {
        String::new()
    } else {
        format!("\n{probe_text}")
    };
    AiGrantRow {
        route,
        pending,
        plugin_id: id.into(),
        fingerprint: text("identity").into(),
        label: format!("{name} {version}").into(),
        name: name.into(),
        version: version.into(),
        used_text: used_text.into(),
        day_text: format_quota_short(day).into(),
        quota_ratio,
        stats_text: stats.clone().into(),
        probe_text: probe_text.into(),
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
            let mut effective_op = op.to_string();
            let mut args = json!({"op": effective_op.as_str(), "id": id.as_str(), "identity": identity.as_str()});
            // 开即授权：把统一的开关操作映射到宿主现有 IPC 协议，保持协议兼容。
            if op == "toggle" {
                use slint::Model;
                let grants = s.get_ai_grants();
                let current = (0..grants.row_count())
                    .filter_map(|i| grants.row_data(i))
                    .find(|r| r.plugin_id == id);
                let Some(row) = current else {
                    return;
                };
                if row.active && row.allowed {
                    effective_op = "revoke".into();
                    args["op"] = json!("revoke");
                } else if !row.active {
                    effective_op = "start".into();
                    args["op"] = json!("start");
                } else {
                    let (day, rpm) = limits(&row.day, &row.rpm).unwrap_or((2000, 6));
                    let route = if row.route == 0 {
                        ""
                    } else {
                        BUBBLE_AI_PRESETS
                            .get((row.route - 1) as usize)
                            .map_or("", |p| p.id)
                    };
                    effective_op = "save".into();
                    args["op"] = json!("save");
                    args["route"] = json!(route);
                    args["day"] = json!(day);
                    args["rpm"] = json!(rpm);
                }
            } else if op == "save" {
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
            let op = effective_op;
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
                        if let Ok(data) = usage.as_ref() {
                            let (total, chat, bubbles, plugins, other) = usage_metrics(data);
                            let ratio = |v: u64| {
                                if total == 0 { 0.0 } else { v as f32 / total as f32 }
                            };
                            s.set_ai_total_text(total.to_string().into());
                            s.set_ai_chat_text(chat.to_string().into());
                            s.set_ai_bubble_text(bubbles.to_string().into());
                            s.set_ai_plugin_text(plugins.to_string().into());
                            s.set_ai_other_text(other.to_string().into());
                            s.set_ai_chat_ratio(ratio(chat));
                            s.set_ai_bubble_ratio(ratio(bubbles));
                            s.set_ai_plugin_ratio(ratio(plugins));
                            s.set_ai_other_ratio(ratio(other));
                        } else {
                            s.set_ai_total_text("--".into());
                            s.set_ai_chat_text("--".into());
                            s.set_ai_bubble_text("--".into());
                            s.set_ai_plugin_text("--".into());
                            s.set_ai_other_text("--".into());
                            s.set_ai_chat_ratio(0.0);
                            s.set_ai_bubble_ratio(0.0);
                            s.set_ai_plugin_ratio(0.0);
                            s.set_ai_other_ratio(0.0);
                        }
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
                        let built_rows: Vec<AiGrantRow> =
                            rows.iter().map(|v| row(v, usage.as_ref().ok())).collect();
                        let auth_count = built_rows
                            .iter()
                            .filter(|r| r.active && r.allowed)
                            .count() as i32;
                        s.set_ai_auth_count(auth_count);
                        s.set_ai_grants(model(built_rows));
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
            name: "翻译助手".into(),
            version: "1.0.0".into(),
            used_text: "200".into(),
            day_text: "2k".into(),
            quota_ratio: 0.1,
            stats_text: "成功 3 · 失败 1 · 成功率 75% · 最近失败：模型繁忙".into(),
            probe_text: "".into(),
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
