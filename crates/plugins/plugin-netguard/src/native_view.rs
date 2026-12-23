//! 静界（NetGuard）宿主原生面板视图构建器。
//! 将当前 `SharedState` 映射为符合 `lumi_sdk::rpc::PanelView` 契约的声明式界面描述。

use std::collections::BTreeMap;

use lumi_sdk::{
    native_panel::MAX_LIST_ITEMS,
    rpc::{
        PanelAction, PanelBadge, PanelFormInput, PanelFormRow, PanelInputPatch, PanelListItem,
        PanelSection, PanelTextLine, PanelToast, PanelTone, PanelView,
    },
};

use crate::{
    SharedState,
    monitor::format_local_time,
    storage::{ManagedApp, RuleState},
};

#[derive(Default)]
pub(crate) struct NativePanelState {
    pub active: bool,
    pub tab: i32,
    pub busy: bool,
    pub revision: u64,
    pub toast_seq: u64,
    pub toast_message: String,
    pub patch_seq: u64,
    pub patch_values: BTreeMap<String, String>,
}

fn clamp_chars(raw: &str, max_chars: usize) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if cleaned.chars().count() <= max_chars {
        return cleaned;
    }
    let mut out: String = cleaned.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn action(id: &str, label: impl Into<String>) -> PanelAction {
    PanelAction {
        id: id.into(),
        label: clamp_chars(&label.into(), 32),
        target_id: String::new(),
        primary: false,
        danger: false,
        enabled: true,
        submit_inputs: false,
        require_non_empty: None,
    }
}

pub(crate) fn build_panel_view(state: &mut SharedState, now: u64) -> PanelView {
    state.native.revision = state.native.revision.saturating_add(1);
    let active_tab = state.native.tab;
    let busy = state.native.busy;
    let mon_active = state.monitor.is_active();
    let total_blocked = state.logs.total_count();
    let allow_mins = state.config.default_allow_minutes;

    let mut tab_rules = action("tab_rules", format!("受控程序 ({})", state.store.apps.len()));
    tab_rules.primary = active_tab == 0;

    let mut tab_logs = action(
        "tab_logs",
        if total_blocked > 0 {
            format!("拦截记录 ({total_blocked})")
        } else {
            "拦截记录".to_string()
        },
    );
    tab_logs.primary = active_tab == 1;

    let mut toggle_mon = action(
        "toggle_monitor",
        if mon_active {
            "● 监控中（点击停止）"
        } else {
            "开启请求监控"
        },
    );
    toggle_mon.danger = mon_active;
    toggle_mon.enabled = !busy;

    let toolbar_left = vec![tab_rules, tab_logs, toggle_mon];
    let mut toolbar_right = Vec::new();
    let mut banner = String::new();
    let mut sections = Vec::new();

    if active_tab == 0 {
        let mut check_all = action("check_all_updates", "检查全部更新");
        check_all.enabled = !busy;
        let mut relock_all = action("relock_all", "全部重锁");
        relock_all.enabled = !busy;
        toolbar_right.push(check_all);
        toolbar_right.push(relock_all);

        let mut browse = action("browse_exe", "选择 EXE");
        browse.enabled = !busy;
        let mut add = action("add_rule", "添加并断网");
        add.primary = true;
        add.enabled = !busy;
        add.submit_inputs = true;
        add.require_non_empty = Some("exe_path".into());

        sections.push(PanelSection::Form {
            id: "add_rule_form".into(),
            rows: vec![
                PanelFormRow {
                    inputs: vec![PanelFormInput {
                        key: "exe_path".into(),
                        label: "程序路径".into(),
                        placeholder: "选择或输入 .exe 路径".into(),
                        stretch: 1,
                    }],
                    actions: vec![browse, add],
                },
                PanelFormRow {
                    inputs: vec![
                        PanelFormInput {
                            key: "github_repo".into(),
                            label: "GitHub 仓库".into(),
                            placeholder: "GitHub 仓库（可选，如 owner/repo）".into(),
                            stretch: 2,
                        },
                        PanelFormInput {
                            key: "current_version".into(),
                            label: "当前版本".into(),
                            placeholder: "当前版本（可选，如 1.2.0）".into(),
                            stretch: 1,
                        },
                    ],
                    actions: vec![],
                },
            ],
        });

        let items = state
            .store
            .apps
            .iter()
            .take(MAX_LIST_ITEMS)
            .map(|app| build_rule_item(app, now, state.logs.count_for_app(&app.id), allow_mins, busy))
            .collect();

        sections.push(PanelSection::List {
            id: "rules_list".into(),
            compact: false,
            empty_text: "暂无受控程序".into(),
            items,
            footer_action: None,
        });
    } else {
        let filter_id = state.log_filter_app_id.as_str();
        let filter_name = if filter_id.is_empty() {
            String::new()
        } else {
            state
                .store
                .apps
                .iter()
                .find(|a| a.id == filter_id)
                .map(|a| a.name.clone())
                .unwrap_or_else(|| filter_id.to_string())
        };

        if !filter_name.is_empty() {
            toolbar_right.push(action("clear_log_filter", "查看全部"));
        }

        let filtered: Vec<_> = state
            .logs
            .records
            .iter()
            .filter(|r| filter_id.is_empty() || r.app_id == filter_id)
            .collect();

        if !filtered.is_empty() {
            let mut clear = action("clear_logs", "清空记录");
            clear.danger = true;
            toolbar_right.push(clear);
        }

        banner = if !filter_name.is_empty() {
            clamp_chars(
                &format!("筛选：{filter_name} · 5 分钟聚合，最多显示 {MAX_LIST_ITEMS} 条"),
                160,
            )
        } else {
            format!("仅记录受控程序的拦截请求 · 5 分钟聚合，最多显示 {MAX_LIST_ITEMS} 条")
        };

        let items = filtered
            .into_iter()
            .take(MAX_LIST_ITEMS)
            .enumerate()
            .map(|(idx, rec)| {
                let target_text = if rec.domain.is_empty() {
                    format!("{}:{}", rec.dest_ip, rec.dest_port)
                } else {
                    format!("{}  ({}:{})", rec.domain, rec.dest_ip, rec.dest_port)
                };
                let mut badges = vec![
                    PanelBadge {
                        text: clamp_chars(&format!("{} {}", rec.protocol, rec.direction), 24),
                        tone: PanelTone::Neutral,
                    },
                    PanelBadge {
                        text: clamp_chars(&format_local_time(rec.last_seen), 24),
                        tone: PanelTone::Neutral,
                    },
                ];
                if rec.count > 1 {
                    badges.push(PanelBadge {
                        text: format!("×{}", rec.count),
                        tone: PanelTone::Amber,
                    });
                }
                PanelListItem {
                    id: clamp_chars(&format!("log-{idx}-{}", rec.app_id), 128),
                    title: clamp_chars(&rec.app_name, 80),
                    highlight: PanelTone::Neutral,
                    badges,
                    count_action: None,
                    toggle: None,
                    actions: vec![],
                    lines: vec![
                        PanelTextLine {
                            text: clamp_chars(&target_text, 260),
                            tone: PanelTone::Neutral,
                        },
                        PanelTextLine {
                            text: clamp_chars(&rec.exe_path, 260),
                            tone: PanelTone::Neutral,
                        },
                    ],
                }
            })
            .collect();

        sections.push(PanelSection::List {
            id: "logs_list".into(),
            compact: true,
            empty_text: if mon_active {
                "监控中，暂无拦截记录".into()
            } else {
                "请求监控未开启".into()
            },
            items,
            footer_action: None,
        });
    }

    let toast = if state.native.toast_seq > 0 && !state.native.toast_message.trim().is_empty() {
        Some(PanelToast {
            seq: state.native.toast_seq,
            message: clamp_chars(&state.native.toast_message, 120),
        })
    } else {
        None
    };

    let input_patch = if state.native.patch_seq > 0 && !state.native.patch_values.is_empty() {
        Some(PanelInputPatch {
            seq: state.native.patch_seq,
            values: state.native.patch_values.clone(),
        })
    } else {
        None
    };

    PanelView {
        revision: state.native.revision,
        busy,
        busy_message: if busy { "正在处理防火墙规则…".into() } else { String::new() },
        toast,
        input_patch,
        toolbar_left,
        toolbar_right,
        banner,
        sections,
    }
}

fn build_rule_item(
    app: &ManagedApp,
    now: u64,
    blocked_count: u32,
    allow_mins: u32,
    busy: bool,
) -> PanelListItem {
    let (status_text, is_temp) = match app.state {
        RuleState::Blocked => ("已断网".to_string(), false),
        RuleState::TempAllowed => {
            let rem = app.remaining_seconds(now).unwrap_or(0);
            (format!("放行中 {:02}:{:02}", rem / 60, rem % 60), true)
        }
    };
    let has_update = app.has_update();
    let version_text = match (app.current_version.is_empty(), app.latest_version.is_empty()) {
        (true, true) => "未检查版本".to_string(),
        (false, true) => format!("当前 {}", app.current_version),
        (true, false) => format!("最新 {}", app.latest_version),
        (false, false) => format!("当前 {} / 最新 {}", app.current_version, app.latest_version),
    };

    let mut badges = vec![PanelBadge {
        text: clamp_chars(&status_text, 24),
        tone: if is_temp {
            PanelTone::Amber
        } else {
            PanelTone::Mint
        },
    }];
    if has_update {
        badges.push(PanelBadge {
            text: "发现新版本".into(),
            tone: PanelTone::Accent,
        });
    }

    let count_action = (blocked_count > 0).then(|| {
        let mut act = action("view_app_logs", format!("已拦截 {blocked_count} 次"));
        act.target_id = clamp_chars(&app.id, 128);
        act
    });

    let mut actions = Vec::new();
    if !is_temp {
        let mut allow = action("temp_allow", format!("放行 {allow_mins} 分钟"));
        allow.target_id = clamp_chars(&app.id, 128);
        allow.enabled = !busy;
        actions.push(allow);
    } else {
        let mut relock = action("relock_rule", "立即重锁");
        relock.target_id = clamp_chars(&app.id, 128);
        relock.primary = true;
        relock.enabled = !busy;
        actions.push(relock);
    }
    if !app.github_repo.is_empty() {
        let mut check = action("check_update", "查更新");
        check.target_id = clamp_chars(&app.id, 128);
        check.enabled = !busy;
        actions.push(check);
    }
    if !app.release_url.is_empty() {
        let mut open = action("open_release", "下载页");
        open.target_id = clamp_chars(&app.id, 128);
        actions.push(open);
    }
    let mut remove = action("remove_rule", "移除");
    remove.target_id = clamp_chars(&app.id, 128);
    remove.danger = true;
    remove.enabled = !busy;
    actions.push(remove);

    let mut lines = vec![PanelTextLine {
        text: clamp_chars(&app.exe_path, 260),
        tone: PanelTone::Neutral,
    }];
    if !app.github_repo.is_empty() {
        lines.push(PanelTextLine {
            text: clamp_chars(
                &format!("GitHub: {}  ·  {}", app.github_repo, version_text),
                260,
            ),
            tone: if has_update {
                PanelTone::Accent
            } else {
                PanelTone::Neutral
            },
        });
    }

    PanelListItem {
        id: clamp_chars(&app.id, 128),
        title: clamp_chars(&app.name, 80),
        highlight: if is_temp {
            PanelTone::Amber
        } else {
            PanelTone::Neutral
        },
        badges,
        count_action,
        toggle: None,
        actions,
        lines,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::NetGuardConfig,
        monitor::{BlockedLogStore, MonitorController},
        storage::RuleStore,
    };
    use lumi_sdk::rpc::Message;
    use serde_json::json;
    use std::collections::HashMap;

    #[test]
    fn builds_valid_panel_views_for_rules_and_logs_under_frame_limit() {
        let mut state = SharedState {
            data_dir: None,
            config: NetGuardConfig::default(),
            store: RuleStore {
                apps: vec![ManagedApp {
                    id: "app-demo".into(),
                    name: "Demo.exe".into(),
                    exe_path: "C:\\Apps\\Demo.exe".into(),
                    rule_name: "Lumi-NetGuard-app-demo".into(),
                    state: RuleState::TempAllowed,
                    allow_started_at: Some(100),
                    allow_until: Some(400),
                    github_repo: "owner/demo".into(),
                    current_version: "1.0.0".into(),
                    latest_version: "1.1.0".into(),
                    release_url: "https://github.com/owner/demo/releases".into(),
                    last_checked_at: None,
                }],
            },
            logs: BlockedLogStore::default(),
            monitor: MonitorController::default(),
            log_filter_app_id: String::new(),
            last_alert_at: HashMap::new(),
            anchor: None,
            native: NativePanelState::default(),
        };

        let rules_view = build_panel_view(&mut state, 160);
        assert!(rules_view.valid());
        assert_eq!(rules_view.revision, 1);
        assert_eq!(rules_view.sections.len(), 2);
        let frame = Message::call(None, lumi_sdk::rpc::PANEL_RENDER, json!(rules_view))
            .encode()
            .unwrap();
        assert!(frame.len() < lumi_sdk::MAX_FRAME);

        state.native.tab = 1;
        let logs_view = build_panel_view(&mut state, 160);
        assert!(logs_view.valid());
        assert_eq!(logs_view.revision, 2);
        assert_eq!(logs_view.sections.len(), 1);
    }
}
