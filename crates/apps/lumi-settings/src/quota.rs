use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver},
    },
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

use lumi_core::{
    config::{Quota, QuotaSource},
    event::{QuotaSnapshot, QuotaStatus},
    secrets,
};
use slint::{Model, ModelRc, VecModel};

use crate::{QuotaAccountRow, QuotaGroupRow, QuotaRingItem, QuotaRow, SettingSelectOption, Settings, native};

pub(super) struct ProviderSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub needs_secret: bool,
    pub needs_endpoint: bool,
    pub accent: [u8; 3],
}

pub(super) const PROVIDERS: &[ProviderSpec] = &[
    ProviderSpec { id: "deepseek", label: "DeepSeek", needs_secret: true, needs_endpoint: false, accent: [77, 107, 254] },
    ProviderSpec { id: "antigravity_cli", label: "Antigravity 本机登录", needs_secret: false, needs_endpoint: false, accent: [95, 146, 230] },
    ProviderSpec { id: "codex_subscription", label: "Codex 订阅", needs_secret: true, needs_endpoint: false, accent: [16, 163, 127] },
    ProviderSpec { id: "gemini_web", label: "Gemini 网页订阅", needs_secret: true, needs_endpoint: false, accent: [66, 133, 244] },
    ProviderSpec { id: "kimi", label: "Kimi / Moonshot", needs_secret: true, needs_endpoint: false, accent: [59, 130, 246] },
    ProviderSpec { id: "kimi_coding", label: "Kimi Coding", needs_secret: true, needs_endpoint: false, accent: [59, 130, 246] },
    ProviderSpec { id: "glm", label: "GLM 智谱", needs_secret: true, needs_endpoint: false, accent: [16, 185, 129] },
    ProviderSpec { id: "minimax", label: "MiniMax", needs_secret: true, needs_endpoint: false, accent: [236, 72, 153] },
    ProviderSpec { id: "opencode_go", label: "OpenCode Go", needs_secret: true, needs_endpoint: false, accent: [168, 85, 247] },
    ProviderSpec { id: "doubao", label: "豆包", needs_secret: true, needs_endpoint: false, accent: [56, 189, 248] },
    ProviderSpec { id: "grok_bot", label: "Grok Bot", needs_secret: true, needs_endpoint: false, accent: [244, 63, 94] },
    ProviderSpec { id: "workbuddy", label: "WorkBuddy", needs_secret: true, needs_endpoint: false, accent: [245, 158, 11] },
    ProviderSpec { id: "kiro", label: "Kiro", needs_secret: false, needs_endpoint: false, accent: [139, 92, 246] },
    ProviderSpec { id: "newapi", label: "New API 中转", needs_secret: true, needs_endpoint: true, accent: [99, 102, 241] },
    ProviderSpec { id: "one_api", label: "One API 中转", needs_secret: true, needs_endpoint: true, accent: [99, 102, 241] },
    ProviderSpec { id: "sub2api", label: "Sub2API 中转", needs_secret: true, needs_endpoint: true, accent: [99, 102, 241] },
    ProviderSpec { id: "relay_general", label: "通用中转站", needs_secret: true, needs_endpoint: true, accent: [99, 102, 241] },
    ProviderSpec { id: "relay_custom", label: "自定义兼容接口", needs_secret: true, needs_endpoint: true, accent: [99, 102, 241] },
    ProviderSpec { id: "codex_cli", label: "Codex 本机登录", needs_secret: false, needs_endpoint: false, accent: [16, 163, 127] },
    ProviderSpec { id: "openrouter", label: "OpenRouter", needs_secret: true, needs_endpoint: false, accent: [101, 116, 139] },
    ProviderSpec { id: "antigravity_oauth", label: "Antigravity Cloud 项目", needs_secret: true, needs_endpoint: true, accent: [95, 146, 230] },
    ProviderSpec { id: "gemini_code_assist", label: "Gemini Code Assist", needs_secret: true, needs_endpoint: true, accent: [66, 133, 244] },
    ProviderSpec { id: "claude_local", label: "Claude 本地缓存", needs_secret: false, needs_endpoint: false, accent: [217, 119, 87] },
    ProviderSpec { id: "codex_local", label: "Codex 本地缓存", needs_secret: false, needs_endpoint: false, accent: [16, 163, 127] },
    ProviderSpec { id: "gemini_local", label: "Gemini 本地缓存", needs_secret: false, needs_endpoint: false, accent: [66, 133, 244] },
    ProviderSpec { id: "antigravity_local", label: "Antigravity 本地缓存", needs_secret: false, needs_endpoint: false, accent: [95, 146, 230] },
];

pub(super) enum ConnectOutcome {
    Connected(QuotaSource),
    Failed(String),
}

static NEXT_SLOT: AtomicU64 = AtomicU64::new(1);

fn new_credential_slot(provider: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    let seq = NEXT_SLOT.fetch_add(1, Ordering::Relaxed);
    format!("quota-{provider}-{nanos:x}-{seq:x}")
}

fn provider_display_name(provider: &str) -> &str {
    let key = provider.trim().to_ascii_lowercase();
    PROVIDERS
        .iter()
        .find(|spec| spec.id == key)
        .map(|spec| spec.label)
        .unwrap_or(provider)
}

#[derive(Default)]
pub(super) struct QuotaPreview {
    sources: Vec<QuotaSource>,
    snapshots: Vec<QuotaSnapshot>,
    pending: Option<(Vec<QuotaSource>, Receiver<Vec<QuotaSnapshot>>)>,
    connecting: Option<Receiver<ConnectOutcome>>,
    connect_status: String,
    connect_generation: i32,
    message: &'static str,
}

impl QuotaPreview {
    pub(super) fn start_connect(
        &mut self,
        provider_idx: usize,
        label: &str,
        endpoint: &str,
        secret: &str,
        verify_online: bool,
        recipient: usize,
    ) -> Result<Option<QuotaSource>, String> {
        if self.connecting.is_some() {
            return Err("正在验证上一个账号，请稍候".into());
        }
        let spec = PROVIDERS
            .get(provider_idx)
            .ok_or_else(|| "未知的额度服务商".to_owned())?;
        let endpoint = endpoint.trim();
        let secret = secret.trim();
        let label = label.trim();
        if spec.needs_endpoint && endpoint.is_empty() {
            return Err(if matches!(spec.id, "antigravity_oauth" | "gemini_code_assist") {
                "请输入关联的 Google Cloud 项目 ID".into()
            } else {
                "请输入中转站或接口的 HTTPS 地址".into()
            });
        }
        if spec.needs_secret && secret.is_empty() {
            return Err("请输入 API Key、Token 或 Cookie".into());
        }
        let account_label = if label.is_empty() {
            spec.label.to_owned()
        } else {
            label.to_owned()
        };
        let slot = if spec.needs_secret {
            let slot = new_credential_slot(spec.id);
            secrets::write(&slot, secret.as_bytes())
                .map_err(|_| "无法写入 Windows 凭据管理器".to_owned())?;
            Some(slot)
        } else {
            None
        };
        let candidate = QuotaSource {
            provider: spec.id.into(),
            account_label,
            endpoint: (!endpoint.is_empty()).then(|| endpoint.to_owned()),
            credential: slot,
            accent_rgb: Some(spec.accent),
        };

        if !verify_online {
            self.connect_status = format!("已保存 {} 账号", candidate.account_label);
            self.connect_generation += 1;
            return Ok(Some(candidate));
        }

        let (tx, rx) = mpsc::channel();
        let pending_status = format!("正在验证 {}…", candidate.account_label);
        let pending_credential = candidate.credential.clone();
        let worker = thread::Builder::new()
            .name("settings-quota-connect".into())
            .spawn(move || {
                let items = lumi_quota::read_sources(std::slice::from_ref(&candidate), &|| false);
                let ok = items
                    .iter()
                    .any(|item| !matches!(item.status, QuotaStatus::Error(_)));
                let outcome = if ok {
                    ConnectOutcome::Connected(candidate)
                } else {
                    if let Some(slot) = &candidate.credential {
                        let _ = secrets::delete(slot);
                    }
                    let reason = items
                        .iter()
                        .find_map(|item| match &item.status {
                            QuotaStatus::Error(msg) => Some(msg.clone()),
                            _ => None,
                        })
                        .unwrap_or_else(|| "未返回可用额度数据".into());
                    ConnectOutcome::Failed(reason)
                };
                match tx.send(outcome) {
                    Ok(()) => native::post(recipient, native::QUOTA_READY),
                    Err(mpsc::SendError(ConnectOutcome::Connected(source))) => {
                        Self::delete_credential(&source);
                    }
                    Err(_) => {}
                }
            });
        if worker.is_err() {
            if let Some(slot) = pending_credential {
                let _ = secrets::delete(&slot);
            }
            return Err("无法启动验证线程".into());
        }
        self.connect_status = pending_status;
        self.connecting = Some(rx);
        Ok(None)
    }

    pub(super) fn poll_connect(&mut self) -> Option<ConnectOutcome> {
        let rx = self.connecting.as_ref()?;
        match rx.try_recv() {
            Ok(outcome) => {
                self.connecting = None;
                match &outcome {
                    ConnectOutcome::Connected(source) => {
                        self.connect_status = format!("已验证并连接：{}", source.account_label);
                        self.connect_generation += 1;
                    }
                    ConnectOutcome::Failed(reason) => {
                        self.connect_status = format!("连接失败：{reason}");
                    }
                }
                Some(outcome)
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.connecting = None;
                self.connect_status = "验证过程意外中断".into();
                Some(ConnectOutcome::Failed("验证过程意外中断".into()))
            }
            Err(mpsc::TryRecvError::Empty) => None,
        }
    }

    pub(super) fn delete_credential(source: &QuotaSource) {
        if let Some(slot) = &source.credential {
            let _ = secrets::delete(slot);
        }
    }

    pub(super) fn sync(
        &mut self,
        settings: &Settings,
        config: &Quota,
        visible: bool,
        refresh: bool,
        recipient: usize,
    ) {
        let sources = if config.enabled {
            lumi_quota::effective_sources(config)
        } else {
            Vec::new()
        };
        if self.sources != sources {
            self.sources = sources;
            self.snapshots.clear();
            self.message = "";
        }
        if let Some((sources, receiver)) = &self.pending {
            match receiver.try_recv() {
                Ok(items) => {
                    if *sources == self.sources {
                        self.message = if items.is_empty() {
                            "暂无额度数据"
                        } else {
                            ""
                        };
                        self.snapshots = items;
                    }
                    self.pending = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.message = "读取额度失败，请重试";
                    self.pending = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if !visible {
            return;
        }
        if self.pending.is_none()
            && !self.sources.is_empty()
            && (refresh || (self.snapshots.is_empty() && self.message.is_empty()))
        {
            let (send, receive) = mpsc::channel();
            let sources = self.sources.clone();
            let worker_sources = sources.clone();
            match thread::Builder::new()
                .name("settings-quota".into())
                .spawn(move || {
                    let items = lumi_quota::read_sources(&worker_sources, &|| false);
                    let _ = send.send(items);
                    native::post(recipient, native::QUOTA_READY);
                }) {
                Ok(_) => self.pending = Some((sources, receive)),
                Err(_) => self.message = "无法启动额度刷新，请重试",
            }
        }
        let busy = self.pending.is_some();
        let message = if !config.enabled {
            "AI 额度监控未开启"
        } else if self.sources.is_empty() {
            "暂未添加额度监控，请添加数据源"
        } else if busy && self.snapshots.is_empty() {
            "正在读取额度…"
        } else {
            self.message
        };
        if settings.get_quota_providers().row_count() == 0 {
            let mut items: Vec<_> = PROVIDERS
                .iter()
                .enumerate()
                .map(|(value, spec)| SettingSelectOption {
                    label: spec.label.into(),
                    value: value as i32,
                })
                .collect();
            // Keep the related Google choices together at the top of the menu.
            items.sort_by_key(|item| match PROVIDERS[item.value as usize].id {
                "antigravity_cli" => 0,
                "gemini_web" => 1,
                "gemini_code_assist" => 2,
                "antigravity_oauth" => 3,
                _ => 4,
            });
            settings.set_quota_default_index(items.iter().position(|option| option.value == 0)
                .map_or(-1, |index| index as i32));
            settings.set_quota_providers(ModelRc::new(VecModel::from(items)));
        }
        settings.set_quota_busy(busy);
        settings.set_quota_connecting(self.connecting.is_some());
        settings.set_quota_connect_generation(self.connect_generation);
        settings.set_quota_connect_status(self.connect_status.as_str().into());
        settings.set_quota_can_refresh(!self.sources.is_empty() && !busy);
        settings.set_quota_interval(config.poll_interval_secs.clamp(1, i32::MAX as u32) as i32);
        settings.set_quota_message(message.into());
        settings.set_quota_accounts(ModelRc::new(VecModel::from(
            config
                .providers
                .iter()
                .map(|source| {
                    let mut parts = Vec::new();
                    if let Some(ep) = &source.endpoint
                        && !ep.is_empty()
                    {
                        parts.push(ep.as_str());
                    }
                    if source.credential.is_some() {
                        parts.push("Windows 凭据已加密保存");
                    } else if source.provider.ends_with("_local") && parts.is_empty() {
                        parts.push("自动查找本机缓存");
                    }
                    QuotaAccountRow {
                        provider: provider_display_name(&source.provider).into(),
                        label: if source.account_label.is_empty() {
                            source.provider.as_str().into()
                        } else {
                            source.account_label.as_str().into()
                        },
                        detail: parts.join(" · ").into(),
                    }
                })
                .collect::<Vec<_>>(),
        )));
        let rows: Vec<_> = self
            .snapshots
            .iter()
            .map(|item| row(item, config.show_remaining))
            .collect();
        let groups = group_rows(&rows);
        settings.set_quota_rows(ModelRc::new(VecModel::from(rows)));
        settings.set_quota_groups(ModelRc::new(VecModel::from(groups)));
    }
}

const RING_PALETTE: [[u8; 3]; 4] = [
    [76, 141, 255], // Sky Blue
    [52, 211, 153], // Emerald Mint
    [147, 128, 237], // Aether Violet
    [245, 158, 11], // Amber Gold
];

fn group_rows(rows: &[QuotaRow]) -> Vec<QuotaGroupRow> {
    let mut order: Vec<String> = Vec::new();
    let mut grouped: std::collections::HashMap<String, (Vec<QuotaRingItem>, Vec<QuotaRingItem>, bool)> =
        std::collections::HashMap::new();

    for item in rows {
        let full = item.label.as_str();
        let (account, metric) = match full.split_once(" · ") {
            Some((acc, met)) => (acc.trim(), met.trim()),
            None => (full.trim(), ""),
        };
        let entry = grouped.entry(account.to_owned()).or_insert_with(|| {
            order.push(account.to_owned());
            (Vec::new(), Vec::new(), false)
        });
        if item.warning {
            entry.2 = true;
        }
        let reset_text = if item.reset.is_empty() {
            String::new()
        } else {
            let trimmed = item.reset.as_str().trim_end_matches(" 重置");
            format!("重置时间 {trimmed}")
        };
        if item.percent >= 0.0 && entry.0.len() < 4 {
            let idx = entry.0.len();
            let [r, g, b] = RING_PALETTE[idx % RING_PALETTE.len()];
            let ring_color = if item.warning && item.percent <= 0.15 {
                slint::Color::from_rgb_u8(239, 83, 80)
            } else {
                slint::Color::from_rgb_u8(r, g, b)
            };
            entry.0.push(QuotaRingItem {
                label: if metric.is_empty() { "额度".into() } else { metric.into() },
                detail: item.detail.clone(),
                reset: reset_text.into(),
                percent: item.percent,
                warning: item.warning,
                ring_color,
            });
        } else {
            entry.1.push(QuotaRingItem {
                label: metric.into(),
                detail: item.detail.clone(),
                reset: reset_text.into(),
                percent: item.percent,
                warning: item.warning,
                ring_color: if item.warning {
                    slint::Color::from_rgb_u8(239, 83, 80)
                } else {
                    item.accent
                },
            });
        }
    }

    order
        .into_iter()
        .filter_map(|account| {
            let (rings, extras, warning) = grouped.remove(&account)?;
            Some(QuotaGroupRow {
                account: account.into(),
                warning,
                rings: ModelRc::new(VecModel::from(rings)),
                extras: ModelRc::new(VecModel::from(extras)),
            })
        })
        .collect()
}

fn row(item: &QuotaSnapshot, remaining: bool) -> QuotaRow {
    let label = if item.account_label.is_empty() {
        &item.provider
    } else {
        &item.account_label
    };
    let (has_accent, accent) = match item.accent_rgb {
        Some([r, g, b]) => (true, slint::Color::from_rgb_u8(r, g, b)),
        None => (false, slint::Color::from_rgb_u8(88, 166, 255)),
    };
    if let QuotaStatus::Error(reason) = &item.status {
        return QuotaRow {
            label: label.as_str().into(),
            detail: reason.as_str().into(),
            reset: Default::default(),
            warning: true,
            percent: -1.0,
            has_accent,
            accent,
        };
    }
    let (detail, percent) = if item.limit > 0.0 {
        let (caption, amount) = if remaining {
            ("剩余", (item.limit - item.used).max(0.0))
        } else {
            ("已用", item.used)
        };
        let ratio = (amount / item.limit).clamp(0.0, 1.0) as f32;
        let text = if item.unit == "%" {
            format!("{caption} {}%", number(amount))
        } else {
            format!(
                "{caption} {} / {} {}",
                number(amount),
                number(item.limit),
                item.unit
            )
            .trim_end()
            .to_owned()
        };
        (text, ratio)
    } else {
        (
            format!("{} {}", number(item.used), item.unit)
                .trim_end()
                .to_owned(),
            -1.0,
        )
    };
    let reset = item
        .reset_at
        .as_deref()
        .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
        .map(|time| {
            format!(
                "{} 重置",
                time.with_timezone(&chrono::Local).format("%m-%d %H:%M")
            )
        })
        .unwrap_or_default();
    QuotaRow {
        label: label.as_str().into(),
        detail: detail.into(),
        reset: reset.into(),
        warning: matches!(item.status, QuotaStatus::Exhausted | QuotaStatus::Warning),
        percent,
        has_accent,
        accent,
    }
}

fn number(value: f64) -> String {
    format!("{value:.2}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_cli_can_be_saved_without_capturing_any_credential() {
        let index = PROVIDERS.iter().position(|spec| spec.id == "codex_cli").unwrap();
        let mut preview = QuotaPreview::default();
        let source = preview
            .start_connect(index, " 本地 Codex ", r"C:\Tools\codex.exe", "stale key", false, 0)
            .unwrap()
            .unwrap();
        assert_eq!(source.provider, "codex_cli");
        assert_eq!(source.account_label, "本地 Codex");
        assert_eq!(source.endpoint.as_deref(), Some(r"C:\Tools\codex.exe"));
        assert!(source.credential.is_none());
        assert_eq!(preview.connect_generation, 1);
    }

    #[test]
    fn google_sources_require_the_project_before_capturing_credentials() {
        for id in ["antigravity_oauth", "gemini_code_assist"] {
            let index = PROVIDERS.iter().position(|spec| spec.id == id).unwrap();
            let result = QuotaPreview::default().start_connect(index, "", "", "test-key", false, 0);
            assert_eq!(result.unwrap_err(), "请输入关联的 Google Cloud 项目 ID");
        }
    }

    #[test]
    fn openrouter_requires_a_key_before_saving() {
        let index = PROVIDERS.iter().position(|spec| spec.id == "openrouter").unwrap();
        let result = QuotaPreview::default().start_connect(index, "", "", "", false, 0);
        assert_eq!(result.unwrap_err(), "请输入 API Key、Token 或 Cookie");
    }

    #[test]
    fn local_cache_providers_can_be_added_without_credentials() {
        for id in ["claude_local", "codex_local", "gemini_local", "antigravity_local"] {
            let index = PROVIDERS.iter().position(|spec| spec.id == id).unwrap();
            let source = QuotaPreview::default()
                .start_connect(index, "", "", "", false, 0)
                .unwrap()
                .unwrap();
            assert_eq!(source.provider, id);
            assert!(source.credential.is_none());
            assert!(source.endpoint.is_none());
        }
    }
}
