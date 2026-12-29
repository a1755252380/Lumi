//! 设置中心原生管理面板（native-panel）视图构建与事件分发

use crate::config::{OfflineModelId, SnapTranslateConfig};
use crate::models::{self, MODEL_SPECS};
use crate::storage_paths::PluginDirs;
use lumi_sdk::native_panel::{
    PanelAction, PanelBadge, PanelListItem, PanelSection, PanelTextLine, PanelToast, PanelToggle,
    PanelTone, PanelView,
};
use serde_json::Value;

#[derive(Debug, Clone)]
pub struct DownloadStatus {
    pub model_id: OfflineModelId,
    pub progress: f32,
}

#[derive(Debug, Clone)]
pub struct NativePanelSnapshot {
    pub revision: u64,
    pub toast_seq: u64,
    pub toast_message: Option<String>,
    pub active_offline: OfflineModelId,
    pub offline_loaded: bool,
    pub rapid_ocr_enabled: bool,
    pub rapid_ocr_loaded: bool,
    pub downloading: Option<DownloadStatus>,
    pub downloading_rapid_ocr: Option<f32>,
}

impl Default for NativePanelSnapshot {
    fn default() -> Self {
        Self {
            revision: 0,
            toast_seq: 0,
            toast_message: None,
            active_offline: OfflineModelId::None,
            offline_loaded: false,
            rapid_ocr_enabled: false,
            rapid_ocr_loaded: false,
            downloading: None,
            downloading_rapid_ocr: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativePanelAction {
    Refresh,
    OpenStandalone,
    UnloadOfflineMemory,
    DownloadModel(OfflineModelId),
    DownloadRapidOcr,
    CancelDownload,
    DeleteModel(OfflineModelId),
    DeleteRapidOcr,
    ToggleModel { id: OfflineModelId, enabled: bool },
    ToggleRapidOcr(bool),
}

pub fn parse_panel_event(params: &Value) -> Option<NativePanelAction> {
    let action_id = params
        .get("action")
        .or_else(|| params.get("action_id"))
        .or_else(|| params.get("id"))
        .and_then(|v| v.as_str())?;

    let checked = params
        .get("checked")
        .or_else(|| params.get("value"))
        .and_then(|v| v.as_bool());

    match action_id {
        "refresh" => Some(NativePanelAction::Refresh),
        "open_standalone" => Some(NativePanelAction::OpenStandalone),
        "unload_offline" => Some(NativePanelAction::UnloadOfflineMemory),
        "cancel_download" => Some(NativePanelAction::CancelDownload),
        "download_rapid_ocr" => Some(NativePanelAction::DownloadRapidOcr),
        "delete_rapid_ocr" => Some(NativePanelAction::DeleteRapidOcr),
        "toggle_rapid_ocr" => Some(NativePanelAction::ToggleRapidOcr(checked.unwrap_or(true))),
        "download_opus_mt" => Some(NativePanelAction::DownloadModel(OfflineModelId::OpusMtInt8)),
        "download_nllb_200" => {
            Some(NativePanelAction::DownloadModel(OfflineModelId::Nllb200600mInt8))
        }
        "delete_opus_mt" => Some(NativePanelAction::DeleteModel(OfflineModelId::OpusMtInt8)),
        "delete_nllb_200" => Some(NativePanelAction::DeleteModel(OfflineModelId::Nllb200600mInt8)),
        "toggle_opus_mt" => Some(NativePanelAction::ToggleModel {
            id: OfflineModelId::OpusMtInt8,
            enabled: checked.unwrap_or(true),
        }),
        "toggle_nllb_200" => Some(NativePanelAction::ToggleModel {
            id: OfflineModelId::Nllb200600mInt8,
            enabled: checked.unwrap_or(true),
        }),
        _ => None,
    }
}

// =========================================================================
// 构造收口：如与本地 lumi-sdk/src/native_panel.rs 字段类型有细微差异，仅改此 3 处
// =========================================================================

fn make_line(text: impl Into<String>, tone: PanelTone) -> PanelTextLine {
    PanelTextLine {
        text: text.into(),
        tone,
    }
}

fn make_action(
    id: &str,
    label: &str,
    primary: bool,
    danger: bool,
    enabled: bool,
) -> PanelAction {
    PanelAction {
        id: id.into(),
        label: label.into(),
        target_id: String::new(),
        primary,
        danger,
        enabled,
        submit_inputs: false,
        require_non_empty: None,
    }
}

fn make_toggle(id: &str, label: &str, checked: bool, enabled: bool) -> PanelToggle {
    PanelToggle {
        id: id.into(),
        label: label.into(),
        target_id: String::new(),
        checked,
        enabled,
    }
}

fn model_action_ids(id: OfflineModelId) -> (&'static str, &'static str, &'static str) {
    match id {
        OfflineModelId::OpusMtInt8 => ("download_opus_mt", "toggle_opus_mt", "delete_opus_mt"),
        OfflineModelId::Nllb200600mInt8 => ("download_nllb_200", "toggle_nllb_200", "delete_nllb_200"),
        OfflineModelId::None => ("refresh", "refresh", "refresh"),
    }
}

pub fn build_panel_view(
    state: &NativePanelSnapshot,
    cfg: &SnapTranslateConfig,
    dirs: Option<&PluginDirs>,
) -> PanelView {
    let any_downloading = state.downloading.is_some() || state.downloading_rapid_ocr.is_some();
    let rapid_installed = dirs
        .map(models::is_rapid_ocr_installed)
        .unwrap_or(false);
    let rapid_active = rapid_installed && state.rapid_ocr_enabled;
    let ocr_item = if let Some(pct_f) = state.downloading_rapid_ocr {
        let pct = (pct_f * 100.0).round() as u32;
        PanelListItem {
            id: models::RAPID_OCR_SLUG.into(),
            title: format!("{} · {}", models::RAPID_OCR_TITLE, models::RAPID_OCR_SIZE_LABEL),
            badges: vec![PanelBadge {
                text: format!("{pct}%"),
                tone: PanelTone::Accent,
            }],
            highlight: PanelTone::Accent,
            count_action: None,
            lines: vec![make_line(
                format!("正在下载并校验 SHA-256（{}%）...", pct),
                PanelTone::Accent,
            )],
            toggle: None,
            actions: vec![make_action("cancel_download", "取消下载", false, true, true)],
        }
    } else if !rapid_installed {
        PanelListItem {
            id: models::RAPID_OCR_SLUG.into(),
            title: format!("{} · {}", models::RAPID_OCR_TITLE, models::RAPID_OCR_SIZE_LABEL),
            badges: vec![PanelBadge {
                text: "未下载".into(),
                tone: PanelTone::Neutral,
            }],
            highlight: PanelTone::Neutral,
            count_action: None,
            lines: vec![make_line(
                format!("未下载（默认使用 Windows 原生 OCR）· {}", models::RAPID_OCR_TIER_LABEL),
                PanelTone::Neutral,
            )],
            toggle: None,
            actions: vec![make_action(
                "download_rapid_ocr",
                "下载模型",
                true,
                false,
                !any_downloading,
            )],
        }
    } else {
        let ocr_hint = if rapid_active {
            if state.rapid_ocr_loaded {
                "已启用高精度 OCR · 模型运行中（闲置自动释放）"
            } else {
                "已启用高精度 OCR · 当前闲置 0 MB 占用"
            }
        } else {
            "已下载就绪，开启右侧开关即可替代 Windows 原生 OCR"
        };
        PanelListItem {
            id: models::RAPID_OCR_SLUG.into(),
            title: format!("{} · {}", models::RAPID_OCR_TITLE, models::RAPID_OCR_SIZE_LABEL),
            badges: vec![PanelBadge {
                text: if rapid_active { "当前 OCR" } else { "已就绪" }.into(),
                tone: if rapid_active {
                    PanelTone::Mint
                } else {
                    PanelTone::Neutral
                },
            }],
            highlight: if rapid_active {
                PanelTone::Mint
            } else {
                PanelTone::Neutral
            },
            count_action: None,
            lines: vec![make_line(ocr_hint, PanelTone::Neutral)],
            toggle: Some(make_toggle(
                "toggle_rapid_ocr",
                if rapid_active { "已启用" } else { "启用高精 OCR" },
                rapid_active,
                true,
            )),
            actions: vec![make_action("delete_rapid_ocr", "删除", false, true, true)],
        }
    };

    let mut items = Vec::with_capacity(MODEL_SPECS.len());

    for spec in MODEL_SPECS {
        let installed = dirs
            .map(|d| models::is_installed(d, spec.id))
            .unwrap_or(false);
        let is_active = installed && state.active_offline == spec.id;
        let dl_pct = state
            .downloading
            .as_ref()
            .filter(|d| d.model_id == spec.id)
            .map(|d| (d.progress * 100.0).round() as u32);

        let (dl_action, toggle_action, del_action) = model_action_ids(spec.id);

        if let Some(pct) = dl_pct {
            items.push(PanelListItem {
                id: spec.slug.into(),
                title: format!("{} · {}", spec.title, spec.size_label),
                badges: vec![PanelBadge {
                    text: format!("{pct}%"),
                    tone: PanelTone::Accent,
                }],
                highlight: PanelTone::Accent,
                count_action: None,
                lines: vec![make_line(
                    format!("正在下载并校验 SHA-256（{}%）...", pct),
                    PanelTone::Accent,
                )],
                toggle: None,
                actions: vec![make_action("cancel_download", "取消下载", false, true, true)],
            });
        } else if !installed {
            // 未下载：灰色弱化状态（Neutral）且无启用开关，直接提供下载按钮
            items.push(PanelListItem {
                id: spec.slug.into(),
                title: format!("{} · {}", spec.title, spec.size_label),
                badges: vec![PanelBadge {
                    text: "未下载".into(),
                    tone: PanelTone::Neutral,
                }],
                highlight: PanelTone::Neutral,
                count_action: None,
                lines: vec![make_line(
                    format!("未下载（暂不可启用）· {}", spec.tier_label),
                    PanelTone::Neutral,
                )],
                toggle: None,
                actions: vec![make_action(
                    dl_action,
                    "下载模型",
                    true,
                    false,
                    !any_downloading,
                )],
            });
        } else {
            let status_hint = if is_active {
                if state.offline_loaded {
                    "已启用为断网离线兜底 · 模型运行中（闲置自动释放）".to_string()
                } else {
                    "已启用为断网离线兜底 · 当前闲置 0 MB 占用".to_string()
                }
            } else {
                format!("已下载就绪，开启右侧开关即可设为离线兜底 · {}", spec.tier_label)
            };

            items.push(PanelListItem {
                id: spec.slug.into(),
                title: format!("{} · {}", spec.title, spec.size_label),
                badges: vec![PanelBadge {
                    text: if is_active { "当前兜底" } else { "已就绪" }.into(),
                    tone: if is_active {
                        PanelTone::Mint
                    } else {
                        PanelTone::Neutral
                    },
                }],
                highlight: if is_active {
                    PanelTone::Mint
                } else {
                    PanelTone::Neutral
                },
                count_action: None,
                lines: vec![make_line(status_hint, PanelTone::Neutral)],
                toggle: Some(make_toggle(
                    toggle_action,
                    if is_active { "已启用" } else { "设为兜底" },
                    is_active,
                    true,
                )),
                actions: vec![make_action(del_action, "删除", false, true, true)],
            });
        }
    }

    let models_path_str = dirs
        .map(|d| d.models_dir.display().to_string())
        .unwrap_or_else(|| "等待宿主目录初始化".into());

    let detail_text = format!(
        "当前 OCR 引擎：{}\n\
         在线主力引擎：{}\n\
         五级翻译路由：L0 本地缓存 → L1 Google (1.5s/熔断) → L2 Edge/MyMemory → L3 本地离线 (ct2rs) → L4 宿主 AI (手动)\n\
         当前离线兜底：{}\n\
         离线内存状态：{}（闲置 {} 秒自动 Drop）\n\
         模型存储目录：{}",
        if rapid_active {
            "RapidOCR PP-OCRv4 (ONNX)"
        } else {
            "Windows 原生 OCR"
        },
        cfg.default_engine.as_str(),
        state.active_offline.display_name(),
        if state.offline_loaded || state.rapid_ocr_loaded {
            "推理会话已加载"
        } else {
            "未加载 · 0 MB"
        },
        cfg.offline_idle_secs,
        models_path_str
    );

    let toast = state.toast_message.as_ref().map(|msg| PanelToast {
        seq: state.toast_seq,
        message: msg.clone(),
    });

    PanelView {
        revision: state.revision,
        toolbar_left: vec![
            make_action("open_standalone", "打开快译浮窗", true, false, true),
            make_action("refresh", "刷新状态", false, false, true),
        ],
        toolbar_right: vec![make_action(
            "unload_offline",
            "释放离线内存",
            false,
            false,
            state.offline_loaded || state.rapid_ocr_loaded,
        )],
        banner: "离线模型默认不启用、不随插件打包；未下载的模型不可选，点击右侧「下载模型」后即可开启高精度 OCR 或断网翻译兜底。".into(),
        busy: false,
        busy_message: String::new(),
        sections: vec![
            PanelSection::List {
                id: "ocr_engine".into(),
                compact: false,
                items: vec![ocr_item],
                empty_text: "暂无可用 OCR 模型".into(),
                footer_action: None,
            },
            PanelSection::List {
                id: "offline_models".into(),
                compact: false,
                items,
                empty_text: "暂无可用离线模型".into(),
                footer_action: None,
            },
            PanelSection::Detail {
                id: "runtime_summary".into(),
                title: "运行态与五级路由摘要".into(),
                body: detail_text,
            },
        ],
        toast,
        ..Default::default()
    }
}