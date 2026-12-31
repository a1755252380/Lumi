//! L3 本地高精离线翻译引擎（CTranslate2 INT8 + ct2rs）
//! 统一驱动轻量 Opus-MT (INT8) 与高精 NLLB-200-600M (INT8)；
//! 严格按需懒加载 + 闲置 60~300s 自动 Drop 释放全部推理内存（0 警告）。

use crate::config::OfflineModelId;
use crate::models;
use crate::storage_paths::PluginDirs;
use crate::translate::TranslateError;
use std::time::{Duration, Instant};

#[cfg(feature = "offline-ct2")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LoadedKey {
    model: OfflineModelId,
    src_is_zh: bool,
}

#[cfg(feature = "offline-ct2")]
struct EngineSlot {
    key: LoadedKey,
    translator: ct2rs::Translator<ct2rs::tokenizers::auto::Tokenizer>,
    last_used: Instant,
}

#[cfg(not(feature = "offline-ct2"))]
struct EngineSlot {
    last_used: Instant,
}

pub struct OfflineTranslatorManager {
    slot: Option<EngineSlot>,
}

impl OfflineTranslatorManager {
    pub fn new() -> Self {
        Self { slot: None }
    }

    pub fn is_loaded(&self) -> bool {
        self.slot.is_some()
    }

    pub fn unload_now(&mut self) {
        self.slot = None;
    }

    pub fn idle_remaining(&self, limit: Duration) -> Option<Duration> {
        self.slot
            .as_ref()
            .map(|slot| limit.saturating_sub(slot.last_used.elapsed()))
    }

    pub fn translate(
        &mut self,
        dirs: &PluginDirs,
        preferred: OfflineModelId,
        text: &str,
        src_is_zh: bool,
    ) -> Result<(String, OfflineModelId), TranslateError> {
        let chosen = self.resolve_available_model(dirs, preferred).ok_or_else(|| {
            TranslateError::OfflineUnavailable(
                "未启用或未下载离线模型，请在「译影 → 管理面板」下载并开启".into(),
            )
        })?;

        #[cfg(feature = "offline-ct2")]
        {
            let target_key = LoadedKey {
                model: chosen,
                src_is_zh,
            };
            let need_load = self.slot.as_ref().map(|s| s.key != target_key).unwrap_or(true);
            if need_load {
                self.slot = None;
                let base_dir = models::model_dir(dirs, chosen).unwrap();
                let load_dir = match chosen {
                    OfflineModelId::OpusMtInt8 => {
                        base_dir.join(if src_is_zh { "zh-en" } else { "en-zh" })
                    }
                    OfflineModelId::Nllb200600mInt8 => base_dir,
                    OfflineModelId::None => unreachable!(),
                };
                let cfg = ct2rs::Config {
                    compute_type: ct2rs::ComputeType::INT8,
                    num_threads_per_replica: 4,
                    ..Default::default()
                };
                let translator = ct2rs::Translator::new(&load_dir, &cfg)
                    .map_err(|e| TranslateError::Other(format!("ct2rs 加载模型失败: {e}")))?;
                self.slot = Some(EngineSlot {
                    key: target_key,
                    translator,
                    last_used: Instant::now(),
                });
            }

            let slot = self.slot.as_mut().unwrap();

            let res = match chosen {
                OfflineModelId::OpusMtInt8 => slot
                    .translator
                    .translate_batch(&[text], &ct2rs::TranslationOptions::default(), None)
                    .map_err(|e| TranslateError::Other(format!("Opus-MT 推理失败: {e}"))),
                OfflineModelId::Nllb200600mInt8 => {
                    let src_lang = if src_is_zh { "zho_Hans" } else { "eng_Latn" };
                    let tgt_lang = if src_is_zh { "eng_Latn" } else { "zho_Hans" };
                    let prefixed = format!("{src_lang} {text}");
                    slot.translator
                        .translate_batch_with_target_prefix(
                            &[prefixed.as_str()],
                            &vec![vec![tgt_lang]],
                            &ct2rs::TranslationOptions::default(),
                            None,
                        )
                        .map_err(|e| TranslateError::Other(format!("NLLB-200 推理失败: {e}")))
                }
                OfflineModelId::None => unreachable!(),
            };

            slot.last_used = Instant::now();
            let translated = res?
                .into_iter()
                .next()
                .map(|(s, _)| s.trim().to_string())
                .unwrap_or_default();
            if translated.is_empty() {
                return Err(TranslateError::Other("离线引擎返回空译文".into()));
            }
            Ok((translated, chosen))
        }

        #[cfg(not(feature = "offline-ct2"))]
        {
            let _ = (chosen, text, src_is_zh);
            Err(TranslateError::OfflineUnavailable(
                "当前构建未启用 offline-ct2 feature（请使用 --features offline-ct2 编译）".into(),
            ))
        }
    }

    fn resolve_available_model(
        &self,
        dirs: &PluginDirs,
        preferred: OfflineModelId,
    ) -> Option<OfflineModelId> {
        if preferred != OfflineModelId::None && models::is_installed(dirs, preferred) {
            return Some(preferred);
        }
        None
    }
}

// 默认构建用无推理资源的槽位验证超时行为，不下载模型。
#[cfg(all(test, not(feature = "offline-ct2")))]
#[test]
fn idle_deadline_tracks_last_inference_not_panel_refresh() {
    let mut manager = OfflineTranslatorManager::new();
    let limit = Duration::from_secs(90);
    assert_eq!(manager.idle_remaining(limit), None);
    manager.slot = Some(EngineSlot {
        last_used: Instant::now() - Duration::from_secs(75),
    });
    for _ in 0..20 {
        assert!(manager.idle_remaining(limit).unwrap() <= Duration::from_secs(15));
    }
    assert_eq!(manager.idle_remaining(Duration::from_secs(60)), Some(Duration::ZERO));
    manager.unload_now();
    assert!(!manager.is_loaded());
    assert_eq!(manager.idle_remaining(limit), None);
}
